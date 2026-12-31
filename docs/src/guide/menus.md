# Menus

Rinch provides native menu support through the `muda` library. Menus use a unified builder API (`Menu` / `MenuItem`) shared between native window menus and system tray context menus.

A build without the `native-menus` feature (`windowing` alone) has no muda and uses the same DOM bar on every platform; see [Without native menus](#without-native-menus).

The builder API itself needs no windowing at all. Two targets have no native menu bar to attach a menu to — Linux, where muda wants a GTK window, and the browser, where there is no window menu — so both render the same menus out of DOM nodes instead. On the desktop that is automatic; on the web it is `rinch_web::mount_with_menu_bar`, covered in [Running on WASM](./wasm.md#mounting-with-a-menu-bar).

## Native Menus

Add a native menu bar with `App::menu`:

```rust
use rinch::prelude::*;
use rinch::menu::{Menu, MenuItem};

#[component]
fn app() -> NodeHandle {
    rsx! {
        div { "Application content" }
    }
}

fn main() {
    let file_menu = Menu::new()
        .item(MenuItem::new("New").shortcut("Ctrl+N").on_click(|| println!("New!")))
        .separator()
        .item(MenuItem::new("Quit").on_click(|| std::process::exit(0)));

    App::new(app)
        .title("My App")
        .size(800, 600)
        .menu(vec![("File", file_menu)])
        .run();
}
```

For apps without menus, just leave `.menu(...)` off. `.menu()` composes with
every other builder method, so a menu bar and custom window props (borderless,
transparent, an icon) go on the same chain — which no `run_*` signature could
express.

## Menu Types

### Menu

A container for menu items, separators, and submenus:

```rust
use rinch::menu::{Menu, MenuItem};

let menu = Menu::new()
    .item(MenuItem::new("Open"))
    .separator()
    .submenu("Recent", Menu::new()
        .item(MenuItem::new("file1.txt"))
        .item(MenuItem::new("file2.txt"))
    );
```

### MenuItem

A clickable menu item with optional shortcut and callback:

```rust
use rinch::menu::MenuItem;

let item = MenuItem::new("Save")
    .shortcut("Ctrl+S")
    .enabled(true)
    .on_click(|| println!("Saving..."));
```

| Method | Type | Description |
|--------|------|-------------|
| `new(label)` | `impl Into<String>` | Create a new item |
| `shortcut(s)` | `impl Into<String>` | Keyboard shortcut |
| `enabled(e)` | `bool` | Whether the item is clickable |
| `on_click(cb)` | `impl Fn() + 'static` | Callback when activated |
| `checkbox(label, signal)` | `Signal<bool>` | A checkbox item; see below |
| `radio(label, signal, value)` | `Signal<T>`, `T` | One option of a radio group; see below |
| `checked()` | | `Some(state)` for a checkbox or radio item, `None` otherwise |

### Checkbox and radio items

A checkbox or radio item is built over a `Signal`, and the signal *is* its
state in both directions (issue #1520):

```rust
use rinch::menu::{Menu, MenuItem};

let sounds = Signal::new(true);
let speed = Signal::new("fast");

let menu = Menu::new()
    .item(MenuItem::checkbox("Play sounds", sounds))
    .separator()
    .item(MenuItem::radio("Fast", speed, "fast"))
    .item(MenuItem::radio("Accurate", speed, "accurate"));

// Read it back:  sounds.get(), speed.get()
// Set it:        sounds.set(false) moves the check mark in every menu built
//                from these items.
```

- **Activating** the item (a click, its shortcut, a tray menu) flips a
  checkbox's signal, or writes a radio option's value to the group's signal,
  *before* its `on_click` callback runs, so the callback reads the new state.
  Activating the option that is already selected leaves it selected.
- **Writing** the signal from anywhere moves the mark: in the native window
  menu bar and a tray menu on Windows and macOS (muda `CheckMenuItem`s), in a
  Linux tray menu (ksni), and in the DOM menu bar on Linux and in the browser
  (a `rinch-app-menu-entry__check` mark before the label, with
  `role="menuitemcheckbox"`/`"menuitemradio"` and `aria-checked`).
- Every item built over one signal is one radio group. Keep a group's options
  next to each other: the Linux tray draws a run of adjacent options of one
  group as a single radio group.
- The item follows the same lifetime rule as a callback: built during a render,
  it belongs to that component, and once the component unmounts (freeing a
  signal it created) the item stops toggling and its mark stops following.

## Menu Callbacks

Callbacks are `impl Fn() + 'static` — no `Send`/`Sync` required. They always run on the main thread, so you can safely capture `Signal`s:

```rust
use rinch::menu::MenuItem;

let count = Signal::new(0);

let item = MenuItem::new("Reset Counter")
    .on_click(move || {
        count.set(0);
        println!("Counter reset!");
    });
```

Callbacks fire both when the user clicks the menu item and when the keyboard shortcut is pressed.

### Callback lifetime

A callback belongs to the component that **created** it — the scope that was rendering when you called `on_click`, which is where the closure captured its `Signal`s. When that component unmounts its signals are freed, so the item stops firing rather than reading freed state (reading a freed signal panics). The callback also runs *inside* that component, so a `Signal` it creates belongs there too — and under the document (and, in an embedded `RinchContext`, the store namespace) that was current where the item was made, so an interceptor it registers is that window's, wherever the click arrives from. An item built outside any component (in `main`) belongs to no document and the thread-global store namespace, wherever it is shown: clicked in an embedded `RinchContext`'s DOM bar it does not see that context's stores (`use_store` panics for a store only the context created), so build such an item inside the context's component.

Ownership is per item, not per menu: one `Menu` may collect items contributed by several components, and each item's callback stops on its own component's unmount. This holds however the item is activated — a native menu click, a tray click, the DOM menu bar on Linux or on the web, or the keyboard shortcut.

Build the menu outside any component — from `main`, before `App::run`, which is what all the examples do — and there is no owner to record, so the callback lives for the life of the app:

```rust
fn main() {
    // Created in main(), so menu callbacks can reference them for the whole run.
    let count = Signal::new(0);

    let file_menu = Menu::new()
        .item(MenuItem::new("Reset").on_click(move || count.set(0)));

    App::new(app)
        .title("My App")
        .size(800, 600)
        .menu(vec![("File", file_menu)])
        .run();
}
```

A callback may rebuild the menu it was dispatched from — including registering new items and shortcuts — from inside its own handler.

Menu ids are also released when the menu that registered them goes away: building a new native menu bar releases the previous bar's, and dropping a `TrayIcon` releases that tray's after taking its icon off the panel. Keep the `TrayIcon` for as long as you want the tray. See [System Tray](platform.md#lifetime-and-threads) for why it has to stay on the thread that built it.

A shortcut consumes the keystroke only when a callback actually runs. A chord belonging to a disabled item, to an item given a `shortcut` but no `on_click`, or to a component that has since unmounted falls through to the app instead of being swallowed — and never shadows a live duplicate of the same chord.

**A shortcut with no Ctrl, Cmd or Alt leaves its key to a focused text field.** While an `<input>` that takes text, a `<textarea>`, the rich-text `Editor` (read-only included) or a custom text target (a `register_focus_target` entry with `on_ime`) holds the keyboard, a chord such as `"/"`, `"N"`, `"Shift+/"`, `"Space"` or `"Delete"` matches nothing: the field types or edits with the key, and the item fires once focus is elsewhere. The keys that yield are letters, digits, punctuation, `Space`, and `Enter`, `Backspace`, `Delete`, `Home`, `End`, `PageUp`, `PageDown` and the arrows. `Escape`, `Tab` and `F1`–`F12` do not, so a bare `"F5"` item still fires from inside a field, and neither does any chord holding Ctrl, Cmd or Alt — except, on Windows, a key AltGr typed: Windows reports AltGr as Ctrl+Alt, so a `"Ctrl+Alt+Q"` item leaves the `@` a German layout types with AltGr+Q to the field, and fires on a real Ctrl+Alt+Q (a press whose text is just the key's own character). On Linux and macOS AltGr is not Ctrl+Alt, and every Ctrl+Alt press is a chord. In the browser, "a text field" is the element the key event is dispatched at (`composedPath()[0]`, so a field inside a shadow root counts), and an element with `contenteditable` counts.

**Other focused controls keep the keys they act on, too** (issue #1290): a closed `<select>` its arrows, `Home`, `End`, `PageUp`, `PageDown`, letters and digits (type-ahead), `Space` and `Enter`; a button, link, checkbox or `tabindex` control `Space` and `Enter`; a focused `RenderSurface` (in the browser, a `<canvas>`) and an open `<select>` popup every key pressed without Ctrl, Cmd or Alt — a game's `W` and `Escape`. A chord with Ctrl, Cmd or Alt still fires from all of them. `App::chord_yield(ChordYield::TextOnly)` (on the web, `rinch::menu::set_chord_yield` before mounting) turns this off: only text fields keep their keys, as before.

**Native accelerators.** On macOS and Windows the window's native menu bar installs each item's accelerator, which the operating system matches before rinch sees the key — so it could not leave a key to a focused control. An item whose chord a control could keep (every chord without Ctrl, Cmd or Alt by default; under `TextOnly`, only the text-field keys) is therefore given **no native accelerator** and is matched by rinch, which asks the focused control first (issue #1284). On Windows the same goes for a Ctrl+Alt chord on a key AltGr can type with (letters, digits, punctuation). On Windows such an item's label still shows its key in the accelerator column; on macOS the label shows no key. This has not been measured on real macOS or Windows hardware.

## Submenus

Create nested menus using `Menu::submenu`:

```rust
use rinch::menu::{Menu, MenuItem};

let view_menu = Menu::new()
    .item(MenuItem::new("Zoom In").shortcut("Ctrl+="))
    .item(MenuItem::new("Zoom Out").shortcut("Ctrl+-"))
    .separator()
    .submenu("Appearance", Menu::new()
        .item(MenuItem::new("Light Theme"))
        .item(MenuItem::new("Dark Theme"))
    );
```

For a submenu inside a rendered `ContextMenu` or `DropdownMenu`, see
[Submenus in rendered menus](#submenus-in-rendered-menus).

## Keyboard Shortcuts

Shortcuts are specified as strings combining modifiers and a key, separated by `+`.

### Modifiers

| Spelling | macOS | Windows / Linux |
|----------|-------|-----------------|
| `Ctrl`, `Cmd`, `Control`, `Meta`, `CmdOrCtrl`, `Command`, `Super`, `CommandOrControl` (also `CommandOrCtrl`, `CmdOrControl`) | one modifier: the native menu shows ⌘; the chord fires with Command **or** Control held | Ctrl; the chord also fires with the Windows/Super key held |
| `Alt`, `Option` | Option | Alt |
| `Shift` | Shift | Shift |

rinch has no way to bind Control and Command separately on macOS: `"Ctrl+K"` and `"Cmd+K"` are the same shortcut.

Modifiers come first and the key last, and a shortcut has exactly one key: `"Ctrl+Shift+C+A"`,
`"Ctrl+N+Shift"` and an unknown modifier such as `"Hyper+N"` are not shortcuts (they warn, below).

### Supported Keys

**Letters:** `A` through `Z`

**Numbers:** `0` through `9`

**Function keys:** `F1` through `F12`

**Special keys:**
- `Enter`, `Return`
- `Escape`, `Esc`
- `Backspace`
- `Tab`
- `Space`
- `Delete`, `Del`

**Navigation:**
- `Home`, `End`
- `PageUp`, `PageDown`
- `Up`, `Down`, `Left`, `Right` (arrow keys)

**Symbols:**
- `=`, `Equal`, `Plus`
- `-`, `Minus`
- `/`, `Slash` · `,`, `Comma` · `.`, `Period` · `;`, `Semicolon` · `'`, `Quote`
- `[`, `BracketLeft` · `]`, `BracketRight` · `\`, `Backslash` · `` ` ``, `Backquote`

**A shortcut names a key, not the character it types.** A character that needs
Shift is spelled as its key plus `Shift`: `"Ctrl+Shift+/"`, not `"Ctrl+?"`.
(Chrome 153 reports that keystroke as `key: "?"`, `code: "Slash"`,
`shiftKey: true`.) The same holds for `Plus`, which is the `=` key *without*
Shift. Punctuation and digit chords are always matched by the physical key and
the modifiers held — the desktop by winit's `KeyCode`, the browser by
`KeyboardEvent.code` — named by where it sits on a US layout; on another
layout such a chord follows the key position, not the printed character.

**A letter chord follows the character, not the physical position (issue
#1170).** `"Ctrl+Z"` fires from whichever key is *labelled* Z, wherever the
active keyboard layout put it — QWERTZ's Y/Z swap, AZERTY's A/Q swap — not
necessarily from the US physical `KeyZ` position. Desktop reads this from
winit's `key_without_modifiers` (ignoring Shift and Caps Lock); the browser
reads `KeyboardEvent.key`, lowercased. When the active layout types no Latin
letter at all for the pressed key — Cyrillic, Thai, Armenian, … — the chord
falls back to the physical key instead, which is the only way such a layout
can reach `Ctrl+C`/`Ctrl+V` at all (the same fix GNOME/GTK have discussed for
their own non-Latin-layout bug). Digit and punctuation chords are never
affected by any of this.

An app (or a user) who wants shortcut *positions* to stay fixed regardless of
the active layout can turn the character matching off:
`App::shortcut_matching(ShortcutMatching::Physical)` on desktop, or
`rinch_web::set_shortcut_matching(ShortcutMatching::Physical)` before mounting
on the web — the same escape hatch VS Code's `keyboard.dispatch` setting and
JetBrains' "use national layout for shortcuts" toggle offer. It affects only
rinch's own chord matching; see the note on macOS/Windows below.

**On macOS and Windows, a window menu bar's item stops going through rinch's
own chord matching once its native accelerator has actually attached to the
window** — the OS then resolves and matches the accelerator muda installs
for it (`NSMenu` on macOS, an accelerator table on Windows) ahead of rinch
ever seeing the key, so matching it a second time would risk firing the
callback twice. That "actually attached" is a recorded fact, not a guess
from which platform the build targets: a window whose handle was not a
Win32 one, whose accelerator table failed to install, or that never attaches
a native bar at all (a borderless window using the DOM bar instead) keeps
matching through rinch's own registry, so its shortcuts are never silently
unreachable. `ShortcutMatching::Physical` has no effect on an item once its
accelerator has attached: the OS, not rinch, decides what counts as "the Z
key" there, following its own per-layout accelerator resolution (character-
based on both platforms, like rinch's default). Linux has no such OS-level
menu-accelerator integration and never attaches one, so its native bar,
every system-tray item, and the DOM menu bar (the browser, and Linux's own
in-app bar) all go through rinch's chord matching — and the override —
exactly as described above. An item whose chord a focused control could keep gets no native accelerator
at all and is matched by rinch (see "Native accelerators" above, #1284).

A shortcut string that names no key (`"Ctrl+?"`, a typo) registers no chord and
logs one `tracing` warning per distinct string. The DOM menu bar (Linux, the
browser) still prints the string beside the item; the native menu on macOS and
Windows derives its accelerator from the same parse as the chord, so it shows
one exactly when a chord is armed.

### Examples

```rust
MenuItem::new("New").shortcut("Ctrl+N")
MenuItem::new("Save As").shortcut("Ctrl+Shift+S")
MenuItem::new("Exit").shortcut("Alt+F4")
MenuItem::new("Zoom In").shortcut("Ctrl+=")
MenuItem::new("Find Next").shortcut("F3")
```

Shortcuts work across platforms - `Cmd` and `Ctrl` are automatically mapped to the platform-appropriate modifier.

In a browser a few of them are the browser's own and cannot be claimed — see
[Running on WASM](./wasm.md#mounting-with-a-menu-bar). It changes nothing about the declaration; the desktop build still gets the chord.

## Platform Behavior

### macOS

On macOS, the menu appears in the system menu bar at the top of the screen, following Apple's Human Interface Guidelines.

### Windows

On Windows, the menu appears attached to the window's title bar.

### Linux

On Linux there is no native menu bar (muda needs a GTK window; winit uses raw
X11/Wayland), so rinch renders the menu bar itself as ordinary DOM inside your
window, 28px tall, from the same `Menu`/`MenuItem` API.

Because it lives in the document, it reserves its space with `padding-top` on a
wrapper around your content — **normal flow content clears it automatically**.

A `position: fixed` element does not: fixed resolves against the real viewport,
so a `top: 0` overlay slides underneath the bar. The bar publishes its height as
`--rinch-window-top-inset`, and full-height overlays should offset by it:

```rust
div { style: "position: fixed; top: var(--rinch-window-top-inset, 0px); bottom: 0; left: 0; right: 0;" }
```

`Drawer`, `Modal`, and top-anchored `Notification`s already handle this. See
[Theming → Window Chrome Inset](./theming.md#window-chrome-inset).

The bar behaves like a native one: click a top-level label to open its menu,
then move across the bar to switch between menus without clicking again. Hover
or click a submenu row to open its flyout, click an item to run it, and click
anywhere else in the window — or press Escape — to dismiss.

Escape rides the same dismiss stack every other rinch overlay uses, so it is
LIFO against `Modal`, `Drawer`, `Popover` and an open `<select>`: the bar
registers at mount, which puts every later overlay above it, and its handler
declines the key outright while no menu is open.

That last one is a full-window overlay rinch renders under the open menu, at
`z-index: 199` against the bar's `201`. It is `position: fixed`, so it covers
the window whichever of the three menu-bar layouts built it — including the
title bar, so clicking there dismisses too.

It was `position: absolute` between issues #527 and #324. Two `z-index`es in
different stacking contexts are never compared; `BorderlessWindow`'s container
was a stacking context purely because of its `overflow: hidden`; and a fixed box
was hoisted clear out to the body, past everything between. So the overlay's
`199` and the menu's `201` were never compared with each other, and the overlay
covered the very menu it sits beneath. Both halves are fixed: `overflow` no
longer creates a stacking context, and a fixed box now stops at its nearest
ancestor stacking context — so the `199` and the `201` meet in one sequence.

**To put an overlay of your own above the menu bar, render it with a `z-index`
above `201`.** Since #324 that is the whole rule, in either window type: the
bar's `201` and your overlay's number are compared in one sequence whether or
not there is an `overflow: hidden` container between them. It used not to be —
a root-level overlay behind a borderless window's container sat above the bar at
*any* `z-index`, because the two numbers were never compared at all. Code that
relied on that asymmetry needs a real `z-index` now.

### Without native menus

The native menus are the `native-menus` feature, which `desktop` turns on. On
Linux and the BSDs muda links GTK 3, though a window there never shows a
native menu, so an app that shows no OS menu bar (a layer-shell panel or dock, a
borderless overlay, a game) can leave it out (#2435):

```toml
rinch = { version = "…", default-features = false, features = ["windowing", "gpu-renderer"] }
```

`windowing` is `desktop` without `native-menus`, and `gpu-renderer` is the GPU
renderer on it (`gpu` is `desktop` plus `gpu-renderer`). Such a build links no
muda, and on Linux and the BSDs no GTK 3; it needs no `libgtk-3-dev` to
build.

The whole menu API stays: `Menu`, `MenuItem`, `App::menu`, shortcuts,
callbacks, checkbox and radio items, `render_with_menu_bar` and
`register_menu_shortcuts`. What a `Menu` set on a window does:

| | with `native-menus` | without |
|---|---|---|
| Linux | the DOM bar | the DOM bar, the same |
| Windows | the Win32 menu bar (the DOM bar in a borderless window) | the DOM bar |
| macOS | the application menu bar | the DOM bar |

Without native menus the bar's chords and callbacks are armed the way the web
arms them, through `register_menu_shortcuts`, when the window's content mounts,
and released when it is torn down; with them, building the native bar arms
them before the event loop starts. On Windows and macOS the DOM bar is logged
once at `debug` level. A tray (`system-tray`) shows muda's menus, so it turns
`native-menus` on.

`a11y`, `collaboration` and `global-hotkeys` imply `windowing`, not `desktop`:
none of them needs the native menus. So an app that lists one of the three
with neither `desktop` nor `native-menus` (with `default-features = false`)
gets the DOM bar for `App::menu` on macOS and Windows too. Add `native-menus`
(or `desktop`) to keep the OS menu bar there.

## Context Menus

### Rendered Context Menu

Use the `ContextMenu` component for a styled, theme-aware context menu:

```rust
use rinch::prelude::*;

ContextMenu {
    ContextMenuTarget {
        div { "Right-click me" }
    }
    ContextMenuDropdown {
        DropdownMenuItem { onclick: || edit(), "Edit" }
        DropdownMenuItem { onclick: || duplicate(), "Duplicate" }
        DropdownMenuDivider {}
        DropdownMenuItem { color: "red", onclick: || delete(), "Delete" }
    }
}
```

The `ContextMenu` component behaves as Chrome's own context menu does (#2170),
and each of these is a prop (see [Component Props › ContextMenu](component-props.md#contextmenu)):

- A right press on the target opens it at the pointer. So do the menu key and
  Shift+F10 with the focus on the target or inside it (`open_on_menu_key`), and
  then the first item is focused; a pointer-opened menu focuses nothing, and the
  arrow keys start from the first or last item.
- It is placed by its measured size: it starts at the pointer, or ends there
  when it only fits to the left; it hangs from the pointer, or stands on it when
  it only fits above. A menu that fits on neither side is shifted back inside,
  4px from the edge (`collision_padding`), and one taller than the window
  scrolls.
- Escape, an item, or a left press outside closes it; that press reaches nothing
  under it. A right press elsewhere closes it and opens the menu of whatever is
  there, at the new point (`reopen_on_context_click`).
- It stacks above modals and notifications: `z-index: 400` from
  `--rinch-context-menu-z-index`, or the `z_index` prop.
- `on_open` can cancel an open; `on_close` hears every close; `opened_fn` makes
  it controlled; `disabled` lets the right press go on to an outer menu.
- It reuses `DropdownMenuItem`, `DropdownMenuDivider` and `DropdownMenuSub`.

One menu can serve many rows: give it no target and open it from code with a
`ContextMenuHandle`:

```rust
let menu = ContextMenuHandle::new();
rsx! {
    ContextMenu { handle: menu.clone(),
        ContextMenuDropdown {
            DropdownMenuItem { onclick: || rename(), "Rename" }
        }
    }
    for row in rows() {
        div {
            key: row.id,
            oncontextmenu: {
                let menu = menu.clone();
                move || {
                    let ctx = get_click_context();
                    menu.open_at(ctx.mouse_x, ctx.mouse_y);
                }
            },
            {row.name.clone()}
        }
    }
}
```

### Submenus in rendered menus

`DropdownMenuSub` is a row that opens a cascading submenu (a *flyout*) beside
it. It goes in a `ContextMenuDropdown`, a `DropdownMenuDropdown` or another
`DropdownMenuSub`, to any depth; its children are the flyout's items:

```rust
ContextMenuDropdown {
    DropdownMenuItem { onclick: || open(), "Open" }
    DropdownMenuSub { label: "New", left_section: TablerIcon::Plus,
        DropdownMenuItem { onclick: || new_file(), "File" }
        DropdownMenuItem { onclick: || new_folder(), "Folder" }
        DropdownMenuSub { label: "From template",
            DropdownMenuItem { onclick: || from_template("report"), "Report" }
        }
    }
    DropdownMenuSub { label: "Sync", disabled: true,
        DropdownMenuItem { "Now" }
    }
}
```

It behaves like Chrome's own context menu, and every choice is a prop
(see [Component Props › DropdownMenuSub](component-props.md)):

- Hovering the row opens the flyout after 400ms (`open_delay`); a press opens it
  at once (`open_on_click`); `open_on_hover: false` leaves only the press and the
  keys.
- Moving onto another row of the same menu closes it after 400ms
  (`close_delay`), so a diagonal move across a neighbouring row on the way into
  the flyout keeps it, and a submenu row merely crossed on the way (into a
  flyout, or out of the menu) does not open. Leaving the menu altogether keeps an
  open submenu open, as Chrome does.
  `safe_triangle: true` adds a pointer-direction tolerance instead (pair it with a
  short `close_delay`).
- It opens to the right of its menu, overlapping it by 3px, its first row level
  with the row that opened it; at the window's right edge it opens on the left
  (`flip`), and at the bottom it moves up (`shift`). It is never clipped by its
  menu's own overflow, on the desktop or in a browser. A flyout whose content
  changes size while open is placed again; a window resize or a display scale
  change closes it, as Chrome
  closes its menus (`close_on_resize: false` places it again instead). A page
  scrollbar appearing is not a resize.
- Choosing an item anywhere in the tree closes the whole menu, `ContextMenu`
  included. A `disabled` submenu never opens.
- Style it per menu through the cascade: `--rinch-dropdown-menu-sub-offset`,
  `--rinch-dropdown-menu-sub-width`, the `.rinch-dropdown-menu__sub-chevron`
  icon (or `chevron` / `hide_chevron`), and the `.rinch-dropdown-menu__sub--opened`
  state class all reach the flyout from a class on the menu or any ancestor.

### Keyboard in rendered menus

While a `ContextMenu` or `DropdownMenu` is open it takes the keys Chrome's menus
do (`keyboard_nav`, on by default):

| Key | Does |
|-----|------|
| ArrowDown / ArrowUp | Next / previous item of the menu the focus is in, wrapping (`loop_focus`). With the focus outside the menu (opened with the mouse), the first / last item. A `ContextMenu` opened from the keyboard starts with its first item focused |
| Home / End | First / last item |
| A letter or digit | Type-ahead (`typeahead`): the next item whose label starts with it; a single match is activated |
| Enter / Space | Activate the focused item |
| ArrowRight / Enter / Space on a submenu row | Open it and focus its first item |
| ArrowLeft in a submenu | Close that submenu; the focus goes back to its row |
| Escape | Close the innermost open submenu, else the menu (`close_on_escape`); the focus goes back to where it was |

An open menu has these keys, and Tab with the focus inside it, before your
`on_app_key` listeners, whenever those were registered (#3090); a key it has no
use for goes on to them, and a closed menu takes nothing. A shortcut of yours
that opened the menu and is still held picks nothing in it.

A text field keeps its own keys: nothing but Escape is taken while one holds the
focus, on the web also an `<input>`, `<textarea>` or editable element of the page
around rinch (#3985). So do a rich-text editor, a widget registered with
`register_focus_target` and a render surface **inside the menu's panel**: they
have each key first, and the menu what a widget or surface declines. Outside the
panel they do not keep an open menu from its keys, except in a dialog opened over
the menu, where whatever has the keyboard keeps it. With several rinch roots on
one web page the same holds across them, save that Escape closes only a menu of
the root that has the focus.
`on_key` is an escape hatch: it is offered each key press the menu would
answer before the menu acts, and returning `true` consumes the key. That
includes Escape: with `close_on_escape` on, the menu offers Escape to `on_key`
and closes only when it returns `false`, so a hook can keep the menu open (to
leave a mode inside it first, say). A key something earlier took never reaches
it: the keyboard interceptor, the focused element's own `onkeydown` (a
submenu's keys: ArrowRight/Enter/Space on its row, ArrowLeft/Escape inside it),
or an overlay in front of the menu, an open submenu included, which closes on
Escape before the menu sees it.

A `DropdownMenu` closes (through `on_close`) when the focus leaves it — its
trigger and its panel — or the window loses the keyboard: Tab past its last
item closes it and moves on, as a WAI-ARIA menu button's menu does
(`close_on_focus_leave: false` turns it off).

### oncontextmenu Event

The `oncontextmenu` prop is available on all HTML elements. It fires on right-click and provides mouse coordinates via `get_click_context()`:

```rust
div {
    oncontextmenu: move || {
        let ctx = get_click_context();
        println!("Right-clicked at ({}, {})", ctx.mouse_x, ctx.mouse_y);
    },
    "Right-click target"
}
```

On Android there is no right button, so a **long press** stands in for it: a
finger held still for 500ms — `ViewConfiguration.getLongPressTimeout()`, the
same deadline the platform's own widgets use — synthesises the same event
through the same dispatch. The press must stay within 8dp to count; moving
further makes it a scroll instead, and lifting before the deadline makes it a
tap. A long press that fires the menu does **not** also fire `onclick`, so a
target can safely carry both.

## Complete Example

```rust
use rinch::prelude::*;
use rinch::menu::{Menu, MenuItem};

#[component]
fn app() -> NodeHandle {
    let file_path = Signal::new(None::<String>);
    let show_about = Signal::new(false);
    rsx! {
        div {
            h1 { "Application with Menus" }
            p {
                "Current file: "
                {|| file_path.get().unwrap_or_else(|| "Untitled".into())}
            }
            if show_about.get() {
                div {
                    h2 { "About My App" }
                    p { "Built with Rinch" }
                }
            }
        }
    }
}

fn main() {
    let file_path = Signal::new(None::<String>);
    let show_about = Signal::new(false);

    let file_menu = Menu::new()
        .item(MenuItem::new("New").shortcut("Ctrl+N").on_click(move || {
            file_path.set(None);
        }))
        .item(MenuItem::new("Open...").shortcut("Ctrl+O").on_click(move || {
            file_path.set(Some("example.txt".into()));
        }))
        .separator()
        .item(MenuItem::new("Save").shortcut("Ctrl+S").on_click(|| println!("Saving...")))
        .item(MenuItem::new("Save As...").shortcut("Ctrl+Shift+S"))
        .separator()
        .item(MenuItem::new("Exit").shortcut("Alt+F4"));

    let edit_menu = Menu::new()
        .item(MenuItem::new("Undo").shortcut("Ctrl+Z"))
        .item(MenuItem::new("Redo").shortcut("Ctrl+Shift+Z"))
        .separator()
        .item(MenuItem::new("Cut").shortcut("Ctrl+X"))
        .item(MenuItem::new("Copy").shortcut("Ctrl+C"))
        .item(MenuItem::new("Paste").shortcut("Ctrl+V"))
        .separator()
        .item(MenuItem::new("Select All").shortcut("Ctrl+A"));

    let help_menu = Menu::new()
        .item(MenuItem::new("Documentation"))
        .item(MenuItem::new("About").on_click(move || {
            show_about.update(|v| *v = !*v);
        }));

    App::new(app)
        .title("My App")
        .size(800, 600)
        .menu(vec![
            ("File", file_menu),
            ("Edit", edit_menu),
            ("Help", help_menu),
        ])
        .run();
}
```
