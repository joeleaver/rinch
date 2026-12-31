# RSX Syntax

RSX is a JSX-like syntax for building UI in Rust. It lets you write HTML-like markup directly in your Rust code.

## How RSX Works

The `rsx!` macro generates DOM construction code that:
1. Creates DOM nodes via `RenderScope`
2. Sets up Effects for reactive expressions `{|| ...}`
3. Wires event handlers

This enables fine-grained reactive updates - when a signal changes, only the affected DOM nodes are updated, not the entire tree.

## Component Signature

Components use the `#[component]` attribute macro and return a `NodeHandle`:

```rust
use rinch::prelude::*;

#[component]
fn my_component() -> NodeHandle {
    rsx! {
        div { "Hello from my component!" }
    }
}
```

The `#[component]` macro injects the `__scope: &mut RenderScope` parameter automatically, which is used by `rsx!` to create DOM nodes and Effects.

## Basic Syntax

```rust
use rinch::prelude::*;

#[component]
fn example() -> NodeHandle {
    rsx! {
        div {
            h1 { "Hello, World!" }
            p { "This is a paragraph." }
        }
    }
}
```

## HTML Elements

Standard HTML elements are written in lowercase:

```rust
rsx! {
    div {
        span { "Text content" }
        button { "Click me" }
        input { type: "text", placeholder: "Enter text..." }
    }
}
```

## Attributes

Attributes are specified after the element name:

```rust
rsx! {
    div { class: "container", id: "main",
        a { href: "https://example.com", "Link text" }
        img { src: "image.png", alt: "Description" }
    }
}
```

Any attribute takes a reactive closure, and only that attribute is rewritten
when the signals it reads change. So a raw form control is bound with the
attribute itself — `input { value: {|| text.get()} }`,
`input { r#type: "checkbox", checked: {|| done.get()} }` — not with the
`value_fn:` / `checked_fn:` props of the `TextInput` and `Checkbox`
components. A `*_fn` name on an HTML element is a compile error that says so
(issue #1591; it used to be written as a `value_fn` attribute that nothing
reads). The components' `value_fn` also skips writing back the value the field
already shows (the #238 echo guard); a raw `value:` writes on every change of
the signals it reads.

### Boolean attributes

A handful of HTML attributes carry no useful string: their **presence** is their
value. `disabled`, `checked`, `readonly`, `required`, `multiple`, `hidden`,
`selected`, `open`, `autofocus` and the rest of the HTML boolean set are all of
this kind, and so are rinch's own `data-disabled`, `data-nofocus`,
`data-trap-focus`, `data-backdrop` and `data-scroll-lock-exempt`.

Write them as a `bool` — static or reactive — and `rsx!` renders the right
*shape* rather than the string:

```rust
let busy = Signal::new(false);

rsx! {
    // true  → `disabled` (present, no value)
    // false → the attribute is removed
    button { disabled: {move || busy.get()}, "Rename" }
}
```

This matters because HTML has no falsey spelling: a present `disabled` attribute
disables the control *whatever* it holds, so `disabled="false"` is still
disabled. Writing the string would make the binding a one-way latch — the
control could turn off and never back on (issue #551).

**The rule is keyed on the attribute's name, not on the value's type**, because
several attributes that take a `bool`-looking value need the literal `"false"`
kept:

```rust
rsx! {
    // `draggable` is an *enumerated* attribute: "true" / "false" are both
    // values, and removing it means `auto`. It keeps the string.
    div { draggable: {move || on.get()} }
    // So do the ARIA states, and rinch's own `data-viewport-ready` — an
    // opt-out whose *absence* means ready.
    div { aria-expanded: {move || open.get()} }
}
```

A closure that yields a *string* into a boolean attribute follows a writer's
truthiness rule: everything is on except `"false"` (any case) and `"0"`, so the
bare `""` that components write stays on.

That rule is the **writer's**, and for the HTML set it is nobody's reader: no
reader of `disabled`, `checked`, `readonly` and their kind has a falsey string on
either backend, because a browser has none (issue #612). rinch's own
`data-disabled`, `data-nofocus`, `data-trap-focus`, `data-backdrop` and
`data-scroll-lock-exempt` — listed as boolean
attributes above — are the exception, and the only one: their readers do honour a
literal `"false"`, on desktop through `rinch_core::dom::data_attr_is_on` and,
for the ones the web reads at all, through selectors like
`[data-nofocus]:not([data-nofocus="false" i])`. That escape is narrower
than the writer's rule, too: `"0"` is **on** for those five.

**Writing one by hand.** `set_attribute` is the *literal* primitive on both
backends: it writes the string you give it, so `set_attribute("checked",
"false")` leaves the attribute **present**, and a present boolean attribute is
true. There are two spellings of off, and neither is a string:

```rust
// Rendering a bool you already have — presence or absence, chosen for you.
node.write_attribute("checked", &flag.to_string());

// Or say it outright.
if flag { node.set_attribute("checked", "") } else { node.remove_attribute("checked") }
```

That was a real divergence until issue #622: the web backend mapped truthiness
onto presence for `checked` and `selected` alone, so the same call unchecked a box
in the browser and checked it on the desktop backend.

On the web, `checked`, `<option selected>` and a media element's `muted` also
drive the control's live property, not only the attribute — a browser stops
mirroring `checked`/`selected`'s attribute into the property once the user has
toggled the control (and never mirrors `muted`'s dynamically at all; HTML reads
it once, at load, to seed `defaultMuted`), and rinch has no such flag, so a
programmatic write keeps winning. `checked`/`selected` follow the attribute's
presence, matching what the desktop backend's `:checked` reads; `muted` is
rinch's own invention — deliberately more dynamic than plain HTML — because
nothing else lets a reactive `muted: {|| m.get()}` binding mute or unmute a
`<video>`/`<audio>` element at all (issue #754). The name is folded
ASCII-lowercase before any of this is decided, so `CHECKED`/`MUTED` written in
any case still mirror (issue #758) — desktop already folds the attribute name
this way (#738); on the web the browser folds the written attribute itself, so
only rinch's own Rust-side matching needed the fold.

These three are also the reason a falsey write of them is never skipped. Turning
a boolean attribute off is otherwise a no-op when the attribute is already gone,
and `write_attribute` skips it to save a restyle — but on the web a user's
toggle (or, for `muted`, a `<video controls>`'s own mute button) leaves the
*property* on with the attribute absent, so the skip was exactly the write that
would have corrected it, and a box the user clicked stayed checked against a
binding that said `false` (issue #687, and #754 for `muted`). `checked`,
`selected` and `muted` now always reach the backend, which is the only layer
that can see the property.

Component props are unaffected — a component's `disabled: bool` is an ordinary
typed field, and the component decides how to render it.

## Event Handlers

Event handlers are `on*` attributes on HTML elements. Pointer/click handlers are
`Fn()` closures; read the cursor position, button, and modifier keys from
`get_click_context()`:

```rust
use rinch::prelude::*;

rsx! {
    div {
        onclick: || println!("clicked"),
        ondblclick: || println!("double-clicked"),
        onmousedown: || {
            let ctx = get_click_context();
            match ctx.button {
                MouseButton::Right => println!("right press"),
                _ if ctx.modifiers.shift => println!("shift+press"),
                _ => println!("press at {}, {}", ctx.mouse_x, ctx.mouse_y),
            }
        },
        onmouseup: || println!("released"),
        onmousemove: || { /* fires on each (coalesced) move over this element */ },
        onmouseenter: || println!("hover in"),
        onmouseleave: || println!("hover out"),
        oncontextmenu: || println!("right-click menu"),
        "Interactive"
    }
}
```

Supported HTML-element event attributes:

| Attribute | Fires | Closure |
|---|---|---|
| `onclick` | Primary press (dispatched on pointerdown — on the web, a touch or pen press that could start a scroll, on a scrolling page or inside a scroller, dispatches on release instead and a scroll drops it; `touch-action: none` keeps it on the press), or Enter/Space on the focused element — see [Keyboard activation](#keyboard-activation). A right or middle press does not run it, on either backend (both did until issue #1093); use `oncontextmenu`, or `onmousedown` with `get_click_context().button`. An overlay backdrop marked `data-backdrop` (`rinch_core::events::BACKDROP_ATTRIBUTE`) is the exception and runs for every button, so a press of any button outside an overlay dismisses it | `Fn()` |
| `ondblclick` | A left double click (issue #3341): after the second of its two `onclick`s, as the browser fires `dblclick`. On the web it is the browser's own event, with the platform's double-click time and distance. On the desktop the second press counts as one when it comes within 500 ms and 5 px of the first, and the handler runs on that press's release. It runs at the nearest element holding both the pressed and the released element, then walks up to the nearest handler as `onclick` does; when the second click's own handler removed or detached the pressed element, the element under the release stands for it. A press that turns into an element drag or a scrollbar drag is no click, so no double click, and a triple click fires one. A press of another button ends the run (left, right, left is no double click), and one made while the second left press is still held cancels its double click (#3362). Browsers differ there: Chrome fires no `dblclick`, Firefox still fires one, and on the web each does its own; the desktop follows Chrome. On the desktop the count runs 1, 2, 3 and starts over, so the fifth press of one fast run fires a second `ondblclick`, where a browser's count keeps rising and fires none. `get_click_context()` gives the release's position and the handler element's box | `Fn()` |
| `onmousedown` / `onmouseup` | Pointer press / release (any button). On a scrollbar both go to the scroller, not to the content under the bar, and so does the release of its thumb wherever the pointer is by then | `Fn()` |
| `onmousemove` | Pointer moves over the element — at most once per event-loop batch on desktop, at the newest position (see [Pointer moves are coalesced](#pointer-moves-are-coalesced)) | `Fn()` |
| `onmouseenter` / `onmouseleave` | Pointer enters / leaves the element, as the DOM's `mouseenter` / `mouseleave` on desktop and the web: moving into the element's descendants or between its children fires neither, one move leaves the elements it left innermost first and then enters the new ones outermost first, and the mouse leaving the window leaves everything it was over. A layout, a scroll or a removal that moves another element under a mouse at rest leaves and enters as a move there would (and moves `:hover` and the cursor), as in Chrome; a removed element is not told it was left. On desktop an inline element in a paragraph's text (a link, a span) is entered over its text and its padding | `Fn()` |
| `oncontextmenu` | Right-click, or a 500ms long press on Android (suppresses the native menu when handled) | `Fn()` |
| `oninput` | `<input>`/`<textarea>` value change, per keystroke | `Fn(String)` |
| `onchange` | Commit boundary: the gesture ends (blur after a modification, Enter, a `<select>` pick) — fires with the final value | `Fn(String)` |
| `onscroll` | Scroll container scrolls, on either axis | `Fn(ScrollEvent)` — `ev.scroll_top` and `ev.scroll_left`. In a `direction: rtl` container `scroll_left` is the browser's: 0 at the start (the right end shown) and negative toward the left, on both backends |
| `onscrollsnapchanging` | A snap container's scroll is headed for different snap targets, as it starts or as a gesture moves | `Fn(SnapEvent)` — `ev.snap_target_block` and `ev.snap_target_inline`, each `Option<NodeId>`. On the snap container; does not bubble. See "Scroll snapping" below |
| `onscrollsnapchange` | A snap container came to rest on snap targets other than the ones it last reported | `Fn(SnapEvent)`, as `onscrollsnapchanging` |
| `ondragstart` … `ondrop`, `ondragend` | Element drag-and-drop. A cancelled drag (Escape; on desktop also a left press or a window blur while it is live, which prove its release went missing) fires `ondragend` (and `ondragleave` on the target, if it is over one), never `ondrop`. A drag whose pointer rests within 32px of the top or bottom of a scroll container under it scrolls that container (not one a `lock_scroll` overlay locks out), and the drop target scrolled under the still pointer hears `ondragenter` / `ondragover` | `Fn()` |
| `onfiledrop`, `onfiledragenter`/`onfiledragleave` | OS → app file drop (desktop only: the browser build dispatches none of the three). `onfiledrop` reads the drop point and its own element's box through `get_click_context()` (`mouse_x`/`mouse_y`, `element_*`), in the same frame as a click's, so dropped files can be placed where they were dropped; it did not until issue #1650 | `Fn(Vec<PathBuf>)` / `Fn()` |
| `ondropfiles` | OS → app file drop on the desktop **and** the web (issue #1771): the files as `LocalFile`s (name, size, path where there is one, bytes read on demand). See [Files From the User](./platform.md#files-from-the-user-web-and-desktop) | `Fn(Vec<LocalFile>)` |
| `onsubmit` | Enter in an `<input>` or `<textarea>` (Shift+Enter in a `<textarea>` inserts a line break instead), read from the control and then up its ancestors — see [Enter in a `<textarea>`](#enter-in-a-textarea) | `Fn()` |
| `onkeydown` / `onkeyup` | A key pressed / released while the element, or a text control or focusable element inside it, holds the keyboard — see [Keys on an element](#keys-on-an-element) | `Fn(&KeyEventData) -> bool` — `true` consumes the key |
| `onwheel` | A mouse wheel, trackpad scroll or trackpad pinch over the element or inside it — see [The wheel on an element](#the-wheel-on-an-element) | `Fn(&WheelEvent) -> bool` — `true` consumes the wheel, and nothing scrolls |
| `onfocus` / `onblur` | The element gains / loses the focus — see [Focus on an element](#focus-on-an-element). They do not bubble: a `div` around a field hears neither | `Fn()` |
| `onfocusin` / `onfocusout` | The element or one inside it gains / loses the focus: `onfocus` / `onblur` that bubble | `Fn()` |
| `onerror` | An `<img>`'s picture failed to load (issues #2202, #2203): the browser's `error` event on the web; on the desktop, once per failure after the layout in which the load's failure arrived (a malformed `data:` URL fails as its `src` is written). `src=""` fails on both, as in Chrome; an `<img>` with no `src` fires nothing. It does not bubble. On the web a source only the app's image scheme understands, answered "not yet", fires it too, as the desktop's loader miss does. The desktop fires it only for `<img>`; on the web it is the browser's event, so a `<video>`, `<audio>` or `<source>` that fails to load runs an `onerror` on it too | `Fn()` |

That list is closed. Any other `on*` name on an HTML element — `onkeypress`,
`onauxclick`, a typo such as `onclik` — is a compile error that lists the
supported events and suggests the nearest one. (Until issue #1590 such a name
was silently wired as a **click** handler.) A component's `on*` props are its
own fields and are not affected.

### Keys on an element

`onkeydown` and `onkeyup` (issue #1678) take a `KeyEventData` (`key` spelled
as `KeyboardEvent.key`, `code`, the four modifiers, `kind`) and answer whether
they **consumed** the key. `true` is a browser listener's `preventDefault()`
plus `stopPropagation()`: the field does not insert the key, Enter runs no
`onsubmit` and activates nothing, Tab moves no focus, and nothing after the
element hears it. A chat composer, Enter to send and Shift+Enter for a new
line:

```rust
textarea {
    value: {|| draft.get()},
    oninput: move |v: String| draft.set(v),
    onkeydown: move |k| {
        if k.key == "Enter" && !k.shift {
            send(draft.get());
            draft.set(String::new());
            true // no line break
        } else {
            false
        }
    },
}
```

A key goes, on desktop and the web alike: a menu shortcut; the rich-text
editor's or a node view's `on_key`; **the focused element's `onkeydown`, then
its ancestors', nearest first, until one consumes it**; the document-level
keyboard interceptor; an open popup's key entry and, for Escape, the dismiss
stack; then the element's own handling. So a `[[` picker in a field inside a
`Modal` takes Escape and the modal stays open. `onkeyup` is offered the same
way; a consuming one stops its ancestors, and the interceptor hears every
release whatever the element answered (a release has no default to prevent).

The walk starts at the element holding the keyboard: a text control, or a
focusable element (`tabindex`, a button, a link, a closed `<select>`). Keys the
rich-text editor holds go to `EditorHandle::on_key`, a focused render
surface's to `set_key_handler`, and an open native `<select>` list keeps its
keys on desktop. A key an input method is composing with is not offered (a
browser marks it `isComposing` or reports it as the `Process` key; desktop,
while the field shows a preedit). One known gap: Safari sends the Enter that
confirms a composition after the composition ends, unmarked (`keyCode` 229
only), and it is offered — an Android soft keyboard's plain Enter can carry
229 too, so refusing it would break Enter there. And
with an input method on, plain characters may arrive as composition text with
no key event at all — use `oninput` for text. A handler that moves the focus
and does not consume the key sends it on to the newly focused field, as Chrome
does. A raw `<input>` or `<textarea>` with only a key handler (no `oninput`)
is still a text field on desktop, as in a browser — and so is one with no
handler at all (issue #2585): `input { id: "q" }` focuses, takes typed text,
selects, undoes and composes on both backends, and its text is read with
`live_value()`. Its `readonly` and `disabled` are honoured, and the non-text
types (`checkbox`, `radio`, `range`, `color`, `file`, the buttons) do not
become text fields by this rule.

A composer's popup needs two more things, both on `NodeHandle`:
`selection_range()` reads the selection back as `(start, end, direction)` in
UTF-16 code units, the unit `set_selection_range` takes; `caret_rect()` (at the
selection's head) and `caret_rect_at(offset)` (at a UTF-16 offset — the start
of a `[[`, so the popup stays put as the query is typed) answer where the caret
is drawn, in logical window px on desktop and client px on the web, the space
`EditorHandle::caret_rect` answers in. See [Reading the selection and the
caret](./focus.md#reading-the-selection-and-the-caret).

### Focus on an element

`onfocus` and `onblur` (issue #2731) fire when the element gains and loses the
focus — a click, Tab, `NodeHandle::focus()`, an overlay moving the focus in,
`autofocus` — and `onfocusin` / `onfocusout` are the same two that bubble, so a
form can hear its fields. The rules are Chrome's, on desktop and the web:

- Moving the focus fires `onblur` on the old element, then `onfocusout` on it
  and its ancestors, then `onfocus` on the new one, then `onfocusin` on it and
  its ancestors.
- An element's `onfocus` fires only while its **window has the keyboard**. The
  window losing it fires `onblur` on the focused element (which keeps the
  focus), and getting it back fires `onfocus` again. So one handler means "a
  key typed now reaches this element":

```rust
let ready = Signal::new(false);
rsx! {
    input {
        onfocus: move || ready.set(true),
        onblur: move || ready.set(false),
    }
}
```

- A focus moved while the window is in the background fires nothing then; the
  element that has the focus when the window comes back hears `onfocus`.
- A focused element that leaves the document hears `onblur` on desktop, if
  its handlers are still alive, as Chrome fires it; on the web it hears what
  the browser fires.

On desktop the events fire where the focus actually moves: after the event
that moved it, and for `NodeHandle::focus()` where the runtime applies the
request (before the next key; Chrome fires them inside `focus()`). A desktop
window is unfocused until the system gives it the keyboard, so a window shown
at start hears its field's `onfocus` at that moment. On the web the browser
fires them; one difference is the rich-text editor: on the web its keyboard is a
hidden text area under `<body>`, so its container hears none of the four there,
where on desktop it hears them as any focused element does.

### The wheel on an element

`onwheel` hears a wheel turn, a two-finger trackpad scroll and a trackpad
pinch over the element, before any scroll container moves. It answers whether
it **consumed** the wheel: `true` is the browser's `preventDefault()` — no
ancestor's `onwheel` is offered it and no container scrolls. `false` lets it go
on as if the handler were not there. The element under the pointer is asked
first, then its ancestors, nearest first, until one consumes it.

The [`WheelEvent`] has the DOM's sign and unit on both backends: `delta_x` and
`delta_y` in logical pixels, positive when the content would move left / up (a
wheel turned towards you scrolls down: a positive `delta_y`). A notched wheel
is 40 px a line, a page the window's height. `x` and `y` are the pointer in
the frame of `get_click_context().mouse_x`, and `modifiers` holds Shift, Ctrl,
Alt and Meta.

A **pinch** arrives as a wheel with `modifiers.ctrl` set, the way browsers
report one (desktop turns a macOS or Wayland pinch gesture into the same
thing), and `zoom_factor()` reads Ctrl+wheel and pinch alike as a scale (100 px
of `delta_y` is a factor of *e*; above 1 zooms in). A canvas that zooms around
the pointer on Ctrl/Cmd+wheel and pinch, and pans on a plain wheel:

```rust
div {
    style: "overflow: hidden; width: 600px; height: 400px",
    onwheel: move |w: &WheelEvent| {
        if w.modifiers.ctrl || w.modifiers.meta {
            zoom_around(w.zoom_factor(), w.x, w.y);
        } else {
            pan_by(-w.delta_x, -w.delta_y);
        }
        true // the page does not scroll, nor zoom for a pinch
    },
}
```

A render surface under the pointer takes the wheel first (its own
`SurfaceEvent::MouseWheel`, or a `Pinch`), and no `onwheel` hears it. A touch
pan on a touchscreen is not a wheel in a browser; on desktop and Android
rinch's touch recogniser scrolls through the same path, so an `onwheel` there
hears a touch pan too.

[`WheelEvent`]: https://docs.rs/rinch/latest/rinch/prelude/struct.WheelEvent.html

### Smooth wheel scrolling

On desktop a mouse wheel's notch **glides**: the scroller moves its 40 px a
line over a fifth of a second, easing in and out, as Chrome scrolls, rather
than jumping there in one frame. A notch that arrives mid-glide adds to where
the glide is headed and carries on at the speed it has, so a fast spin of the
wheel is one continuous movement. The curve is Chromium's own: CSS
`ease-in-out`, 200 ms for a notch of up to 120 px, falling to 100 ms for 480 px
or more.

- A **trackpad** or a **high-resolution wheel** reports pixels, and scrolls
  directly, as in a browser. So does the debug server's `scroll`.
- The notch picks its scroller when it arrives, by the same rule as before: the
  nearest under the pointer that can still move that way, so a list at its end
  hands the notch to the scroller around it. A notch into a scroller whose
  glide is already headed for its end goes nowhere, as a browser latches it.
- `onwheel` hears the notch once, when it arrives, with its whole distance.
  `onscroll` fires on every frame the glide moves the scroller, as in Chrome.
- A frame of a glide is a scroll offset change and a repaint of the scroller,
  never a layout.
- Anything else that scrolls the scroller mid-glide wins, and the glide stops
  there: a `set_scroll_top`/`set_scroll_left`, a press on its scrollbar, the
  editor revealing its caret as you type, a trackpad. So does a `lock_scroll`
  dialog opening over it.

It is a choice an app can turn off: `App::new(app).smooth_wheel_scroll(false)`
makes every notch scroll its whole distance at once, and
`RinchApp::set_smooth_wheel_scroll` changes it while the app runs (an embedded
`RinchContext`: through `app_mut()`; send `PlatformEvent::MouseWheelLines` for a
line wheel and it glides there too). Smooth scrolling does not follow the
reduced-motion preference by itself. An app that wants it to can pass the
preference to `smooth_wheel_scroll(!rinch::prefers_reduced_motion())`; the
preference comes from the OS or `App::reduced_motion`, #2209; the getter is native-only
(it does not exist in a web build). On the web the browser scrolls,
with its own smoothing and its own settings, and none of this applies.

### Pointer moves are coalesced

On desktop, winit can report several pointer moves between two frames — a
1000 Hz mouse does. The shell keeps only the newest one and hands it to the app
before the next other event (so a press is judged where the pointer last was)
or at the end of the batch. Hover, `onmousemove`, `data-ondragover` /
`data-ondragmove` and a `Drag::absolute()` / `Drag::percent()` `on_move` all
see one move per batch, at the latest position. This is the browser's model:
it dispatches `pointermove` at most once per frame. A component drag's layout
runs once per frame too, not once per move.

### One pointer-capture drag at a time

`Drag::start()` ends any drag that is already live before arming its own, and
it ends it through that drag's `on_cancel` — never its `on_end`. Usually a
press arming a drag while another is live means the earlier drag's release was
lost (a context menu or a window-manager grab swallowed it, or it went to
another rinch document on the same thread — a DevTools window, a second
embedded `RinchContext`), so there is no trustworthy position to commit. On a
touch screen it can also be a second finger: rinch-web dispatches a second
finger's press, and a drag it arms cancels the first finger's while that finger
is still down — there is one drag at a time, not one per finger. On desktop any
press of the second finger does that, but a finger that was already resting on the
window neither moves the drag nor ends it: a drag follows the finger that started
it. A touch the system takes away (a rejected palm, a compositor gesture) ends its
drag through `on_cancel`. Keep teardown
in `on_cancel` and it runs on every ending but a commit — and an unmount of
the component that armed the drag, which drops it without calling back.

A drag whose release never arrives is ended the same way, through
`on_cancel` at the last position `on_move` saw, exactly once; the release, if
it turns up later, commits nothing. On rinch-web that happens on the first move
that reports the button up. A desktop move carries no button state, so desktop
asks the operating system instead: while a press gesture is live, on a turn of
the event loop that moved the pointer and at most every 50 ms, the shell asks
whether any mouse button is physically held (X11 on Linux and the BSDs,
Windows and macOS can answer; Wayland cannot). When the OS says none is, and
still says so on a move that comes at least 50 ms later, the drag is ended on
that move. The wait is there because the OS can be ahead of the events: a
release it has already processed may still be on its way to the window, and
that release must commit the drag rather than find it cancelled. So a stranded
drag stops following the pointer within about 100 ms of the missed release,
counted in moves: it ends on the first move after that. Desktop also ends it on the next event that proves the
release was missed: a **left press** (handled before the press reaches any
handler, so nothing it dispatches sees the old drag) or the window **losing
focus**. On Wayland, those two are the only signals, and until one arrives the
stranded drag keeps following the pointer. Each of these ends also ends a
stranded element drag (cancelled: `ondragend`, no `ondrop`), a scrollbar-thumb
drag, a text-selection drag and a render surface's press. The OS is asked only
about a press the mouse made: a touch or pen gesture is left to the press and
blur rules. On Windows, the query cannot see the buttons while a secure desktop
(a UAC prompt) is in front; that prompt also takes focus, and the blur ends the
drag first.

Three consequences on desktop. A window blur mid-drag cancels the drag even
when its release would still have arrived (on X11 and Wayland a global hotkey
or a held Alt+Tab can blur the window during a healthy drag). A drag armed by
the middle or right button is cancelled by a left press made while it is held.
And a drag armed with no button down — from a shortcut or a timer, then placed
with a click — is cancelled by that click, as the web cancels it on its first
move. Arm a `Drag` from a press (`onclick` or `onmousedown`) and none of this
reaches a normal gesture.

A drag ends on the release of the button that started it. On desktop a right
or middle release while the left button still holds a drag is a chord, not the
end of it: a left-armed `Drag` keeps following the pointer and commits on the
left release, and the same holds for an element drag (it is not dropped), a
scrollbar-thumb drag and a text-selection drag. A drag armed by a right press
ends on the right release, and a drag armed outside any press (a timer) belongs
to whichever button was pressed last. The web gets this from the browser, whose
`pointerup` fires only once every button is up.

`onscroll` fires once per container that moved, whichever axis moved it, and
its [`ScrollEvent`] payload carries **both** offsets — so a horizontal-only
scroller reports its position rather than an unchanging `scroll_top`
(issue #177). It fires whatever moved the box, as a browser's `scroll`
does: the wheel, a scrollbar drag, a key, and a programmatic scroll too — a
`set_scroll_top`/`set_scroll_left`/`scroll_to`, a `scroll_into_view()` (Tab
focus scrolls the focused element into view this way), a caret kept in view,
or layout clamping an offset that is past the end. On desktop a programmatic
scroll's event comes after the frame's layout, not inside the call, and a
write that leaves the box where it was fires nothing, so a handler that
writes back the offset it was told does not loop.
`ScrollEvent` is `#[non_exhaustive]`: read its fields by name,
and construct one (in a test, say) with `ScrollEvent::new(top, left)` rather
than a struct literal.

```rust
div {
    style: "overflow: auto; width: 200px; height: 100px",
    onscroll: move |ev: ScrollEvent| {
        column.set((ev.scroll_left / char_width) as usize);
    },
    // …wide content…
}
```

[`ScrollEvent`]: https://docs.rs/rinch/latest/rinch/prelude/struct.ScrollEvent.html

**The page scrolls by `<html>`'s `overflow`** (issue #3501), as the viewport
does in a browser: `html { overflow: hidden }` stops the page scrolling, and
`html { overflow-y: auto }` scrolls it whatever `<body>` says. With `<html>` at
`visible` (its default), `<body>`'s overflow decides, and rinch's default is
`auto`. A `<body>` you make a scroll container with a height of its own
(`body { overflow: auto; height: 100% }`) keeps scrolling under a `hidden`
`<html>`, as it does in Chrome.

**A scroll offset stays in range**, as in a browser: `set_scroll_top()` and
`set_scroll_left()` stop at either end, so "follow the newest line" is

```rust
log.set_scroll_top(log.scroll_height());   // or log.scroll_to_bottom()
```

A browser lays out at the write. On desktop, a write made after a change that is
not laid out yet is brought into range by the frame's layout instead: until then
`scroll_top()` reads the value you wrote. A `scroll_height()` read after the
change is still the old height, but writing it goes to the new end all the same
(so do not use it to cap an offset in the batch that grows the content: write the
offset, and let the range cap it; and to stay at the old end while content is
added below, write nothing, as the offset does not move by itself). What counts is what has changed by the time of
the write: an effect that scrolls before the effect that adds the row has run
stops at the old end, in a browser too.
A write that ends where the box already was fires no `onscroll`.

An element whose `overflow` does not apply or does not scroll (`display: inline`,
`display: contents`, `overflow: visible`), or that is hidden with `display: none`
(its own or an ancestor's), is at 0 and ignores a write. One that was scrolled
before it became so is back where it was once it scrolls again, with no
`onscroll`. If there is less to scroll by then, it stops at the new end, and one
`onscroll` says so (Firefox fires none: there, read `scroll_top()` once it is
shown). To start a panel at its top each time it is shown, write
`set_scroll_top(0.0)` after showing it.

To keep an offset yourself (to save it with the session, or for a panel that is
removed rather than hidden), read it **before** hiding the panel and write it
**after** showing it. In between `scroll_top()` is 0 and a write is lost:

```rust
// Hiding: read first.
saved.set(panel.scroll_top());
shown.set(false);

// Showing: write last.
shown.set(true);
panel.set_scroll_top(saved.get());
```

**`scroll-behavior: smooth`** (issue #2291) animates a *programmatic* scroll of
the box it is on, as a browser does: a `set_scroll_top`/`set_scroll_left`, a
`scroll_into_view()` / `scroll_to_fraction()` (the editor's caret reveal as you
type included) and `NodeHandle::scroll_to`. The page scroller takes it from the
root element (`html { scroll-behavior: smooth }`), as the viewport does in a
browser; `<body>`'s own value applies only to a `<body>` that scrolls itself
(`body { overflow: auto; height: 100% }` under a `hidden` `<html>`). The scroll glides on the curve Chrome uses for it — `sqrt(distance)`
frames of 60 Hz, so 400 px in a third of a second, never longer than 1.5 s —
with `onscroll` on every frame. Right after a smooth write `scroll_top()` still
reads the old offset, as `scrollTop` does in a browser. A second write mid-way
retargets the glide; a wheel, a scrollbar drag or an instant write stops it.

```rust
// `scrollTo({top: 0, behavior})`: overrides the stylesheet either way.
list.scroll_to(None, Some(0.0), ScrollBehavior::Instant);   // jump
list.scroll_to(None, Some(0.0), ScrollBehavior::Smooth);    // glide
list.scroll_to(None, Some(0.0), ScrollBehavior::Auto);      // as the CSS says
```

**`scroll-padding` and `scroll-margin`** shape what a `scroll_into_view()`
(Tab focus and the editor's caret reveal included) brings into view, as
`scrollIntoView` does in a browser: the scroller's `scroll-padding` is kept
clear inside its scrollport, so a row scrolled up to stops below a 48px sticky
header with `scroll-padding-top: 48px` on the scroller, and the target's
`scroll-margin` is brought into view around it. A percentage is of the
scrollport's size. The page scroller takes `scroll-padding` from the root
element (`html { scroll-padding-top: 48px }`), as the viewport does; `<body>`'s
own applies only to a `<body>` that scrolls itself. `scroll_to_fraction()`
places the target in its vertical scroller without either, on both desktop and
the web; the scrollers further out, and the other axis, read both as
`scroll_into_view()` does.

**Scroll snapping** (issue #3630) works as in Chrome: a scroller with
`scroll-snap-type` stops each scroll at a snap position of its children's
`scroll-snap-align` (`start`, `end`, `center`; two values are block then
inline). `mandatory` always snaps, `proximity` only within a third of the
scrollport; `scroll-snap-stop: always` keeps a page key from passing that child.
Its `scroll-padding` narrows the scrollport the children align in, and a
child's `scroll-margin` grows the box that aligns. A child taller (or wider)
than the scrollport can be scrolled through, and snaps at its edges.

```rust
rsx! {
    div {
        style: "display: flex; overflow-x: auto; scroll-snap-type: x mandatory",
        div { style: "flex: 0 0 100%; scroll-snap-align: center", "One" }
        div { style: "flex: 0 0 100%; scroll-snap-align: center", "Two" }
        div { style: "flex: 0 0 100%; scroll-snap-align: center", "Three" }
    }
}
```

On the desktop every scroll snaps: a wheel notch or an arrow key steps to the
next position, Page Up / Page Down to the one nearest a page on, Home / End to
the ends; a touchpad, a scrollbar drag or a drag's auto-scroll moves freely and
glides to the nearest position once it stops (on macOS, Windows and Wayland
once the fingers lift and any coast ends, or half a second after fingers stop
moving; elsewhere 150 ms after the last movement). A touchpad flick snaps where
its coast is headed, as Chrome does.
`set_scroll_top`, `scroll_to`, `scroll_into_view()` and `scroll_to_fraction()`
land on the snapped position (`scroll-behavior: smooth` glides to it). After a
layout a scroller stays on the child it was snapped to, as Chrome does. Not
done: touchscreen flings. On the web the browser snaps.

`onscrollsnapchanging` and `onscrollsnapchange` (issue #3694) tell a snap
container which children it snaps to, as Chrome's `scrollsnapchanging` and
`scrollsnapchange` do. Each gets a `SnapEvent`: `snap_target_block` is the child
it snaps to vertically and `snap_target_inline` the one horizontally, `None` on
an axis it does not snap (or, for `proximity`, where no child is in reach).
Turn an id into a handle with `NodeHandle::handle_for`.

- `onscrollsnapchanging` fires as soon as the child a scroll is headed for
  changes: at the start of a wheel notch, a key, a fling or a smooth
  `scroll_to`, naming where it will stop, and as a touchpad, scrollbar drag or
  auto-scroll moves, naming where it would snap if it stopped there.
- `onscrollsnapchange` fires once the scroll has come to rest on children other
  than the ones it last reported. A scroll that ends where it started fires
  neither, and a write the snap sends back to the same child fires nothing.
- A programmatic write fires `onscrollsnapchanging`, then `onscroll`, then
  `onscrollsnapchange`. So does a layout that takes away (or replaces) the
  child a scroller rests on; one that only moves it fires nothing.
- A scroller's first snap (on mount, or when it starts snapping or scrolling
  again) fires `onscrollsnapchange` alone. `scroll-snap-type: none` fires one
  naming no children; losing its box or its overflow fires nothing.
- The page's own snapping fires at `<body>`, on both backends.

```rust
let current = Signal::new(None::<NodeId>);
rsx! {
    div {
        style: "height: 300px; overflow-y: auto; scroll-snap-type: y mandatory",
        onscrollsnapchange: move |ev: SnapEvent| current.set(ev.snap_target_block),
        // … children with `scroll-snap-align`
    }
}
```

On the web the browser fires both, and rinch hands them to the same handlers;
Firefox has neither event yet, so there they never fire.

`scrollbar-gutter` reserves no room, since rinch's scrollbars are overlays that
take none.

`RinchApp::set_smooth_programmatic_scroll(false)` makes every such scroll land
on the next frame, with no glide (the hook for the OS reduced-motion setting, #2209, which rinch does
not read on the desktop yet). On the web the browser does all of this itself.

**Keyboard scrolling** (issue #2977). When no text field or editor has the key
and no handler took it, the keys scroll as they do in Chrome: an arrow 40 px,
Page Up / Page Down and Space / Shift+Space seven-eighths of the scrollport,
Home / End (Ctrl too; Cmd+Up / Cmd+Down on macOS, Option+Up / Down a page) to
the start or the end. What scrolls is the focused box's nearest scroller that
can still move that way, else the scroller you last pressed in, else the page; a
scroller at its end hands the key on to the one around it, and a fixed box
(a header) hands it to the page. Space on a focused button, form control or
`<summary>` (or a node with its own `onclick`)
still activates it; on a focused link it scrolls, as in Chrome (Enter follows
the link). The scroll glides over 150 ms, Chrome's keyboard curve, with
`onscroll` on every frame; `smooth_wheel_scroll(false)` (one switch for every
user scroll, as Chrome has one) makes it jump. CSS `scroll-behavior` does not
apply to it: it is for programmatic scrolls, in Chrome as here. A key handler
that consumes the key (an element's `on_key`, the app's key listeners)
keeps it from scrolling.

On desktop a scroll offset is kept on the **device pixel grid** (issue #1543),
so scrolled text moves by whole device pixels and does not re-space as it
scrolls: at a display scale of 125% the offsets are multiples of 0.8px. The
`ScrollEvent` offsets and `scroll_top()` report that snapped value, so
`set_scroll_top(10.33)` at 125% reads back 9.6. Do not compare an offset you
wrote with one you read back for equality.

**Scroll geometry** reads as the DOM's on both backends (issue #3212):
`client_height()` / `client_width()` are the **padding box** less any
scrollbar that takes room (`clientHeight`; desktop's bars are overlays and take
none), `client_top()` / `client_left()` the top and left border widths, and
`scroll_height()` / `scroll_width()` the scrollable overflow measured from the
padding box's edge (the end padding counts only in a box that scrolls),
never less than the client size (`scrollHeight`). All six answer 0 for a node
with no CSS box: `display: none`, `display: contents`, an inline span. So
`scroll_height() - client_height()` is how far a box scrolls, and a row is in
view while it lies between `scroll_top()` and `scroll_top() + client_height()`
from the padding edge. Until #3212 the desktop answered the content box, which
was short by the padding.

`oninput` and `onchange` follow HTML semantics and are **not** aliases (they
were before issue #226): `oninput` fires on every keystroke with the live
value, while `onchange` fires once when the typed gesture *ends* — focus
leaves the control after a modification, Enter commits explicitly, or a
`<select>` commits a pick — and only if the value actually changed since the
control was focused. Use `oninput` for live previews and controlled inputs,
`onchange` for validate-on-commit, autosave-on-leave, and undo bracketing.
On Enter, `onchange` fires before `onsubmit`, and the eventual blur does not
re-fire an already-committed value. Enter commits **single-line inputs
only** — in a `<textarea>` (as in HTML) the gesture runs until blur, where
Enter inserts a line break instead (see [Enter in a
`<textarea>`](#enter-in-a-textarea)). Like the
browser's `change`, the event bubbles: `data-onchange` on an ancestor of the
control receives the commit too.

Mouse and click handlers read per-event data from `get_click_context()`:
`mouse_x`/`mouse_y`, element bounds (`relative_x()`, `percent_x()`, …),
`button` (`MouseButton::{Left, Middle, Right}`), and `modifiers`
(`shift`/`ctrl`/`alt`/`meta`). These behave identically on the desktop and web
(WASM) backends.

The element bounds are the box the element is **painted** in, which is what
`getBoundingClientRect()` reports on the web — so a CSS transform on the
element or any ancestor moves and resizes them, and a `position: fixed`
element reports its viewport box rather than one displaced by its ancestors
(#203). That is what makes `Drag::percent()` and `percent_x()` read correctly
inside the `left: 50%; top: 50%; transform: translate(-50%, -50%)` centring
idiom, and inside a `transform: scale()` zoom container. `mouse_x`/`mouse_y`
are unchanged — still plain viewport coordinates, which is what popup
placement in `DropdownMenu`, `Select` and `ContextMenu` reads them as. For a
*rotated* element the bounds are the axis-aligned bounding box, the same
approximation the browser makes.

### Keyboard activation

**Enter** and **Space** on a keyboard-focused element run its `onclick` — the
same handler as a pointer press, on both backends. What Tab can reach differs
by backend: on web the browser makes `<button>`, `<a href>` and the like Tab
stops on its own; on desktop only an element with `tabindex` (or a text input)
is a Tab stop today, so a bare `<button>` needs `tabindex="0"` there (issue
#252). The handler receives a `ClickContext` whose cursor sits at the
element's centre (`mouse_x`/`mouse_y` = the middle of `element_x`/`element_y`
+ size), with `button: Left` and no text hit, so placement logic that reads
`get_click_context()` (a `Select` flipping to fit the viewport, say) keeps
working for a keyboard user. Those bounds are the *painted* box, the same one a
pointer press reports, so a transformed element activates to the same numbers
either way in. Ctrl/Meta chords are left alone; Shift and Alt
ride along in `modifiers`.

On desktop, activation latches once per physical press (a held key does not
repeat). On web, two routes cover the two kinds of element:

- **Natively activatable elements** — `<button>` and `<summary>` on Enter or
  Space, `<a href>` on Enter, checkbox/radio inputs on Space — use the
  browser's own activation: the `click` the browser synthesises is what
  dispatches the handler. The browser's semantics apply, so `<a href>` also
  **navigates** on Enter (exactly as a mouse click on it already does), a
  checkbox still toggles, and a held Enter repeats at the browser's key-repeat
  rate. Where the browser has no activation for a key — **Space on a link**
  — rinch dispatches it from `keydown` instead (the handler runs, the page
  does not scroll, and nothing navigates), matching desktop.
- **`tabindex` elements** (a `<div tabindex="0">` such as a `Tree` node) get no
  browser click, so rinch dispatches from `keydown`: once per press, and the
  key is consumed for the whole press — including its auto-repeats — so a held
  Space neither re-activates nor scrolls the page. Elements the browser
  focuses on its own without `tabindex` (a keyboard-focusable scroll
  container, `<video controls>`) keep their keys: Space there scrolls or plays,
  it does not activate the clickable around them.

Neither route double-fires with the mouse: a pointer press dispatches from
`pointerdown`, and the trailing `click` of that same gesture is suppressed,
even if a key was pressed while the button was held. So is the extra click a
`<label>` fires at its control when it reaches a handler the press already ran;
one that reaches a different handler runs it, once (see [Labels](#labels)
below). A press that dispatched nothing has
nothing to duplicate, so its clicks are not suppressed: a `<label for="x">`
**outside** every handler, whose `<input id="x">` sits inside a clickable
wrapper, activates that wrapper once by mouse as it does by keyboard (issue
#272; desktop runs the same label activation itself, #866 — see
[Labels](#labels) below). The same rule lets a click through when something else
swallowed the press: a third-party widget (a map, a chart) inside a clickable
card that stops its own `pointerdown` from propagating now activates the card
on release, as a browser's own `click` would — stop `click` too if the widget
must not. Clicks with no pointer gesture behind
them — assistive technology (whose clicks are *trusted*, with no pointer or
key event of their own on Firefox/WebKit), `element.click()` — are honoured
once, and a click a handler raises itself (`hidden_input.click()`) does not
re-enter that handler. Enter inside an `<input>`/`<textarea>`, an editable
region or the rich-text editor is never an activation of a surrounding
clickable; it is the `onsubmit` gesture described above (or, in a
`<textarea>` with no `onsubmit`, a line break). An element with no
live handler in its ancestry is a quiet no-op — the key falls through to the
browser, so Tab and scrolling keep their usual meaning.

A **mouse press focuses the nearest focusable ancestor** of what it hits, like a
browser — so a clicked `tabindex` element owns Enter/Space straight away,
without having to be reached by Tab first. A component that wants the keys for
itself (a code editor, a keyboard-driven grid) registers for them; see
[Keyboard Focus](./focus.md).

### Labels

A press on a `<label>` activates the control it labels, on both backends, as a
browser does: the control is **focused** and then **clicked**. The control is
the element the label's `for` names (`label { "for": "email", "Email" }`, then
`input { id: "email" }`), or, with no `for`, the first labelable element inside
the label (`button`, `input` other than `hidden`, `meter`, `output`,
`progress`, `select`, `textarea`). A `for` naming nothing labelable labels
nothing — it does not fall back to a descendant. Focusing a text field puts the
caret where `focus()` would; a `<select>` is focused closed. "Clicked" means
the nearest `onclick` above the control runs, after the label's own, so
`label { "for": "c" }` beside `div { onclick: …, input { r#type: "checkbox",
id: "c" } }` runs that `onclick` once per press — and so does a label with an
`onclick` of its own: the label's runs, then the control's (issue #2033).
On desktop the activation runs on the **press**, as every desktop `onclick`
does, where a browser waits for the click (press and release on the label): a
press that is dragged off the label, or that starts a text selection in a
`user-select: text` label, still activates the control on desktop. Only the
nearest `onclick` above the control runs; a browser's forwarded click bubbles
through all of the control's ancestors.

Not activated: a press on interactive content inside the label (a `button`,
a link, the control itself — that press is the element's own), a right or
middle press, and a disabled control (its own `disabled`, or a
`<fieldset disabled>` around it). A handler the press already ran is not run
again by the label's click: `Checkbox`, `Radio` and `Switch` put their
`onchange` on the `<label>` that wraps their `<input>`, and one press toggles
them once. A browser runs such a handler twice; rinch-web suppresses the
second as the gesture's duplicate (#272, #2033) and desktop never raises it
(#866).

**A `checked` rinch writes is the app's.** Once rinch has written an input's
`checked` (a `Checkbox`, `Switch` or `Radio` with `checked_fn`, a raw
`input { r#type: "checkbox", checked: {|| on.get()} }`, or a static
`checked: true` / `checked: false`), a click that runs an
`onclick` on or above it does not toggle it on its own: the handler changes
the state, and `.checked`, `:checked` and what assistive technology reads
follow the state, by mouse, by Space and on a press of the label (issue
#3169). A handler that leaves the state alone leaves the box as it was. This
is the desktop's rule, where `:checked` is the attribute and nothing else.
A static `checked:` with an `onclick` therefore never moves, on the web as on
the desktop: bind it to state the handler changes. A checkbox with no `checked:`
at all still toggles natively on the web, and
so does one that reports itself through its own `oninput`/`onchange`, even
inside a clickable row: those read `.checked` after the browser's toggle.
`TextInput`'s and `Textarea`'s labels are not yet associated with their field,
so a press on them focuses nothing on either backend (#2034).

### Enter in a `<textarea>`

Enter has two meanings in a multi-line field, and which one it takes is the
author's declaration:

| Field | Key | What happens |
|---|---|---|
| `<textarea>` | Enter, no `onsubmit` | inserts a line break |
| `<textarea>` | Enter, with `onsubmit` | runs `onsubmit` — nothing is inserted |
| `<textarea>` | **Shift+Enter** | always inserts a line break |
| `<input>` | Enter / Shift+Enter | commits (`onchange`, then `onsubmit`); never inserts |

So a notes field takes line breaks with no ceremony, a chat composer sends on
Enter and takes a break on Shift+Enter, and a single-line `<input>` is
unchanged — a line break is not representable in its value.

A value wider than a single-line `<input>` stays on one line, as in a browser
(#1721): it is clipped to the field's content box and scrolled horizontally to
keep the caret in view. Moving the caret or typing past an edge scrolls by the
least that shows it, focusing a field whose caret is out of view centres it,
and losing focus scrolls back to the start (Chrome 155's behaviour). Clicks,
the selection highlight, the caret, `NodeHandle::caret_rect` and the IME
candidate box all follow the scroll. A `<textarea>` wraps at its content
width and scrolls vertically (#827): its text is clipped to the field, a caret
moved or typed past the top or bottom scrolls by the least that shows it, the
mouse wheel and the overlay scrollbar scroll it when its text is taller than
the box, and it keeps its scroll position when it loses focus, as in a
browser.

`onsubmit` is read the way `onchange` is: from the control, then up its
ancestors, so an `onsubmit` on the wrapper around a field submits that field.
One backend difference to know about: on web, **Shift+Enter in an `<input>`
does nothing** (the browser's own Enter path is what desktop's commit stands
in for), while on desktop it commits like a plain Enter.

The break is an ordinary edit: it moves the caret, fires `oninput` with the new
value (`\n` included) and is one Backspace away from gone. On Android the soft
keyboard is told per focused field which kind it is serving, so a `<textarea>`
gets a keyboard whose Enter types a newline instead of an action key that ends
the input session.

### Moving between lines

ArrowUp and ArrowDown move the caret one **visual** line in a `<textarea>` — a
line the text soft-wrapped onto counts, as in a browser — aiming at the column
the first of a run of vertical moves started from, so a short line in between
does not pull the caret left for good. On desktop this reads the same text
layout a click is hit-tested against, so the caret lands where a click at that
height would put it. ArrowUp on the first line goes to the start of the text and
ArrowDown on the last line to its end; in a single-line `<input>` that is all
they do (Chrome's behaviour on Linux and Windows). Shift extends the selection.
Without Shift a selection collapses, moving from its start (up) or its end
(down). In an `<input type="number">` they step its value instead, as in
Chrome: up or down by its `step` (1 by default), kept within `min` and
`max`, an empty field starting from 0. Each step fires `oninput` and then
`onchange` at once; a `readonly` one does not step.

An `<input type="range">` takes the keyboard focus as a control, not a text
field. ArrowUp and ArrowRight raise it by a step and ArrowDown and ArrowLeft
lower it (Left and Right swap when it is `dir="rtl"`), Page Up and Page Down
move it a tenth of its range, and Home and End go to `min` and `max`. A key
that changes the value writes it to the `value` attribute and fires `oninput`
and then `onchange`. Its value is kept on its range and step, as a browser
keeps it.

The pointer works it as in Chrome. A press focuses it (any button) and, with
the primary button, moves its thumb's centre to the pointer and fires
`oninput`; a press on the thumb itself grabs it where it is. Dragging then
follows the pointer wherever it goes, outside the input and the window too,
firing `oninput` at each change, and the release fires `onchange` once if the
value moved. The track is the input's content box and the thumb is Chrome's
16px square, so a 200px range from 0 to 100 reads 23 at 50px in. A disabled
range takes no press.

rinch draws the range as Chrome does: a round thumb on a rounded track across
the box, the part before the thumb in `accent-color` (inherited; `auto` is
Chrome's blue), with Chrome's disabled, pressed and dark `color-scheme`
colours. A `background` or `border` of your own is then not drawn, though the
border keeps its space; `box-shadow` and `outline` are. As in Chrome, the
thumb of a range too small for it is drawn and pressed past the box (at zero
width or height too) unless `overflow` clips it, and the range's `color`,
which `accent-color: currentcolor` names, is a grey of its own until you set
one. `appearance: none`
draws your background and border and none of the control, the thumb included
(rinch has no `::-webkit-slider-thumb`): give the input a size and draw your
own slider over it, or use the `Slider` component.

Where a soft-wrapped line is shorter than the column aimed at, the caret goes
to the line's wrap point — after its last character, and after the space the
line broke at — and is drawn at the end of that line, as in a browser. The end
of one visual line and the start of the next are the same text offset, so the
caret carries an *affinity* saying which of the two it is drawn at; the next
ArrowUp, ArrowDown, Home or End moves from the line it is drawn on, and any
other caret change (typing, a click, a horizontal arrow) puts it back at the
start of the lower line. Up to #941 desktop had no affinity and stopped one
character short instead, which in text with no spaces (CJK) left the caret a
column short.

Home and End in a `<textarea>` go to the start and end of the caret's
**visual** line, soft-wrapped lines included; Ctrl+Home and Ctrl+End go to the
start and end of the whole text. Shift extends the selection. These are the
Windows and Linux keys; macOS has its own, below.
Without Shift a selection collapses and moves from its head — the end the
caret is at — rather than from its start or end as ArrowUp and ArrowDown do,
which is what Chrome does. In a single-line `<input>` Home and End go to the
ends of the value. A Home or End moves the caret off the column a run of
vertical moves was aiming at, so the next ArrowUp or ArrowDown aims from where
the caret now is; one that leaves the caret where it was keeps that column, as
in Chrome.

End on a soft-wrapped line goes to its wrap point, with the caret drawn at the
end of the line, as in a browser: when the wrap is at a space the caret is
after that space, so a character typed there goes after it — `abcd abcd Xabcd`,
as Chrome types it.

On macOS the desktop keys are the platform's (Cocoa's, which Chrome and Safari
follow in their text controls), not Windows' with Cmd for Ctrl (issue #951):

| Keys | Windows / Linux | macOS |
|------|-----------------|-------|
| Word left / right | Ctrl+Left / Ctrl+Right | Option+Left / Option+Right |
| Visual line's start / end | Home / End | Cmd+Left / Cmd+Right |
| Start / end of the text | Ctrl+Home / Ctrl+End | Cmd+Up / Cmd+Down |
| Delete a word backward / forward | Ctrl+Backspace / Ctrl+Delete | Option+Backspace / Option+Delete |

A word is the rich-text editor's word (issue #1619): a run of punctuation is a
word apart from the letters beside it, so `foo-bar|` + Ctrl+Backspace leaves
`foo-` and Ctrl+Right from `|path/to/file` stops at `path|`, while `3.14`,
`1,000`, `don't` and `snake_case` are one word each. In a `<textarea>` a line
break is one stop: Ctrl+Right at a line's end moves just past it. Ctrl+Left
does not leave the caret's line (from an indented line it stops at the line's
start, as in Chrome) unless the caret is exactly at the line's start, where it
moves just before the break, to the previous line's end (Chrome's textarea
leaves the caret there). A word delete still never crosses a line break: beside one it
deletes just the break.

Shift extends with each of them. On macOS Home and End leave the caret where it
is (they scroll the field there, and desktop does not scroll a field's text),
and Shift+Home / Shift+End extend the selection to the start / end of the text.
The rich-text editor's caret keys follow the same table on desktop. Not done on
macOS: Ctrl+Left / Ctrl+Right (Cocoa's line moves) move one character, Option+Up /
Option+Down (paragraph moves) move one line, Cmd+Backspace (delete to the line's
start) deletes one character, and the Emacs keys (Ctrl+A / E / K / F / B / N / P)
are not bound.

A word delete in a `<textarea>` never crosses a line break: right after one it
deletes just the break, as Chrome does. Words are split at whitespace only, so
`foo-bar` is one word where a browser stops at the hyphen (#1619). In a password
field a word is the whole value: a word delete removes everything before (or
after) the caret and a word move goes to its start or end, so neither shows
where its spaces are.

### Sizing a `<textarea>`

A `<textarea>` holds its value in its `value` attribute, and has no content to
size against. Text written as its child — `textarea { "hi" }`, or a parsed
`<textarea>hi</textarea>` — is its *default* value, as in HTML: the field shows
and edits it, and follows it when it changes (a reactive
`textarea { {|| draft.get()} }`) — until the user edits the field or something
sets its `value`. That is HTML's dirty value flag, which focusing and blurring
do not set (#1186); from then on a child change updates only the default value
(`defaultValue` on the web), and the field keeps what the user typed. The rule
is the same on the desktop and on rinch-web, `value` writes included (#1222):
a write equal to the shown text sets the flag too, as a script `.value` write
does in Chrome, and removing the `value` attribute is a write of `""` — the
field empties and stays dirty, since no script write clears the flag again.
(A browser's form reset does; the desktop has no form reset.) A child change while the field is focused and
unedited keeps the caret at its offset, clamped to the new text, as in Chrome.

**A text child is not a controlled value.** Until #1206, rinch-web wrote a
textarea's `value` from its children on every change (#100), so
`textarea { {|| draft.get()} }` with `draft.set(String::new())` after a submit
cleared the field there even after the user had typed — and did not on the
desktop. It no longer does on either backend. For a field the app keeps in step
with a signal, bind the value itself — a `value_fn` on the `Textarea`
component, or a reactive `value:` on the raw element — which reaches the field
whether or not the user has typed:

```rust
let draft = Signal::new(String::new());
rsx! {
    div {
        Textarea {
            value_fn: move || draft.get(),
            oninput: move |v: String| draft.set(v),
        }
        // or, on the raw element:
        // textarea { value: {|| draft.get()}, oninput: move |v: String| draft.set(v) }
        button { onclick: move || { send(draft.get()); draft.set(String::new()); }, "Send" }
    }
}
```

It sizes the field no more than a value does. An `<input>`'s
children are not shown at all, and neither is an **element** child of a
`<textarea>` — a `div` built into one through rsx or `append_child` has no
box, draws nothing and does not size the field (#1178), as in a browser. A control with no `width` is as wide as its
`cols` (a textarea, default 20) or `size` (a text `<input>`, default 20)
average characters of its font, as in a browser, and a textarea reserves a
scrollbar's width beside them (#1177). A
textarea's height comes from `rows`, which reserves that many lines plus
padding and border — 2 rows when unset, matching HTML.
`rows` is read as HTML reads it: the leading digits (`"3abc"` is 3, `"2.5"` is
2), and 2 when there are none or they come to zero:

```rust
rsx! {
    textarea { rows: "6" }                        // six lines tall
    textarea { style: "min-height: 200px;" }      // or size it with CSS
}
```

`min-height`, `max-height` and an explicit `height` all work as usual: `height`
overrides the `rows` height outright, `min-height` acts as a floor so the taller
of the two wins, and `max-height` caps it. The `rows` height is the textarea's
*content* height, as in a browser, so a `min-height: 0` textarea in a flex
column can shrink below it. An `<input>` is sized the same way from one line.
The `Textarea` component exposes the same thing as `min_rows`.

## Components

Components are custom UI elements written in PascalCase. They implement the `Component` trait and render directly to DOM nodes:

```rust
rsx! {
    Button { variant: "filled", color: "blue", onclick: || println!("clicked"),
        "Click me"
    }

    Alert { icon: TablerIcon::InfoCircle, color: "blue", title: "Info",
        "This is an informational message."
    }
}
```

Note: Shell-level constructs like windows, menus, and themes are configured at the runtime level via props, not in RSX.

### Attributes on a component

A component's props are the fields of its struct, so `Group { gap: "xs" }` sets
a field. A **hyphenated** name can never be a Rust field, so `rsx!` treats one
written on a component as an attribute for the component's **root DOM
element**, applied after `Component::render` — the same route the universal
`style:` and `class:` props take:

```rust
rsx! {
    // The whole toolbar takes clicks without taking the keyboard; no wrapper div.
    Group { gap: "xs", data-nofocus: "", aria-label: "Formatting",
        Button { onclick: move || ed.command("toggleBold"), "B" }
    }
}
```

That covers `data-*`, `aria-*` and any other hyphenated name (issue #433). The
rules are the HTML element's rules:

- A **boolean attribute** — the HTML set and rinch's own `data-disabled`,
  `data-nofocus`, `data-trap-focus`, `data-backdrop` and
  `data-scroll-lock-exempt` — is written as a
  presence for a truthy value and **removed** for a falsey one
  ([Boolean attributes](#boolean-attributes)). Any other attribute is written as
  the string.
- A **reactive** value, `data-state: {|| state.get()}`, is an effect on the root
  that rewrites the attribute when its signals change, and re-renders nothing —
  on a component that re-renders for a reactive struct prop too (issue #1190):
  the effect belongs to the current render, so a change to the attribute's
  signals updates the root in place and the component keeps its local state.
  When the component re-renders for its struct prop, every attribute is written
  again on the new root, and a reactive one gets a fresh effect there. The same
  holds for `style:`, `class:` and the style shorthands.
- **The caller writes last.** An attribute the component also writes on its own
  root takes the caller's value at mount, and a falsey boolean removes the
  component's. After that the last write wins: a component effect that later
  writes the same attribute overwrites the caller's value, and a reactive
  attribute overwrites it back only when its own signals change. That includes
  rinch's own wiring attributes: a caller's `data-rid` on a component replaces
  the id of the component's own click handler, so it stops firing. Don't.

A bare unhyphenated name — `title`, `id`, `role` — is a struct field on a
component, and a component that does not declare one does not compile. That is
deliberate: `Alert`, `Modal`, `Drawer`, `Notification`, `FloatingPanel` and
`BorderlessWindow` declare a `title` that means a heading, and `rsx!` cannot
tell the two meanings apart. **Quote the name** to mean the HTML attribute
(issue #1653):

```rust
rsx! {
    Button { "title": "Delete the row", "id": "delete", onclick: …, "Delete" }
    // The heading prop and the tooltip, side by side:
    Alert { title: "Heads up", "title": "Shown on hover", "Body" }
    // Reactive, and surgical: only the attribute is rewritten.
    Badge { "title": {move || format!("{} unread", n.get())}, "New" }
}
```

A quoted name is always the attribute of that name, whatever the component
declares, and it follows every rule above (boolean attributes, reactive values
that re-render nothing, the caller writing last). It takes any attribute name —
`"title"`, `"id"`, `"role"`, `"lang"`, `"dir"`, `"tabindex"`, and hyphenated
ones (`"data-2x"`, which a bare spelling cannot even tokenize).
`ActionIcon` and `CloseButton` also take a bare `title` prop of their own (see
the [component reference](component-props.md#actionicon)).

On an **HTML element** a quoted name is the same attribute as the bare one,
except that it is never anything else: `div { "p": "x" }` is an attribute named
`p`, where `p:` is the padding shorthand, and `"value_fn"` is an attribute where
`value_fn:` is refused. These are compile errors, on any element:

- a name that is not an attribute name (`""`, `"two words"`, `"1st"`, a non-ASCII
  letter): it must start with an ASCII letter, `_` or `:`, then ASCII letters,
  digits, `-`, `_`, `.` or `:`;
- `"style"`, `"class"`, `"key"` and `"ref"`, which `rsx!` gives its own meaning
  (merged styles and classes, the `for` key, the node ref): write them unquoted;
- `"on…"`, an event handler content attribute — a string of script, which rinch
  never runs: write the handler unquoted, `onclick: move || …`.

### Keeping a handle to an element: `ref:`

`ref: target` hands you the `NodeHandle` of the element it is written on, so you
can reach an inner element later (to focus it, measure it, read its live value)
without searching for it again from a root you saved (issue #1779). `target` is
a `Signal<Option<NodeHandle>>` you create:

```rust
#[component]
fn search_bar() -> NodeHandle {
    let field: Signal<Option<NodeHandle>> = Signal::new(None);
    let popup_at = Signal::new((0.0_f32, 0.0_f32));
    rsx! {
        div {
            input { ref: field, placeholder: "Search" }
            button {
                onclick: move || {
                    if let Some(rect) = field.get().and_then(|f| f.bounding_rect()) {
                        popup_at.set((rect.x, rect.y + rect.height));
                    }
                },
                "Suggest"
            }
        }
    }
}
```

- The signal is set to `Some(handle)` when the element is built (after its
  attributes and children, just before it is attached to its parent), and back
  to `None` when the element goes: the `if` branch it is in is hidden, its `for`
  row is removed, the component that built it unmounts or re-renders. A clear
  only happens while the signal still holds that element, so a branch shown in
  its place, or a component's next render, keeps the new one.
- It is an ordinary signal: an effect or `{|| …}` closure that reads it runs
  again when the element arrives or goes. The set happens **during the build**:
  outside a batch (a mount, an effect re-rendering a branch) a reader runs right
  then, while the element is not yet attached to its parent, so
  `bounding_rect()` answers `None` there. Read the handle from an event handler,
  or once the tree is mounted.
- One signal shared by several elements (`ref:` inside a `for`) holds the last
  one built, and is cleared when **that** element goes — even if another element
  that named it is still mounted. Give each element its own signal when you
  need each one.
- On a component, `ref:` is the component's **root** element, like `style:` and
  `class:`. On a component that re-renders it follows each new root.
- `ref` is a Rust keyword; `ref:` and `r#ref:` both work. `r#ref:` used to
  write an HTML attribute named `ref` (or set a component field named `ref`);
  it now means this binding.

### Where an element is now: `bounding_rect()`

`NodeHandle::bounding_rect()` answers, synchronously, the box an element is
painted in: viewport-relative logical pixels, the frame of a click's
`ClickContext` (`element_x` …) and of `bounds_signal()`, so a transform on the
element or an ancestor moves and scales it, and a scroll moves it. On the web it
is `getBoundingClientRect()`. An inline element (`<span>`, `<a>`, `<strong>`)
answers the box around its fragments on its lines — a wrapped one, the union of
all of them, without the white space hung at a line's end — and so do a click's
`element_*` fields and its `bounds_signal()` on desktop, as in a browser. On desktop it is the box as of the **last layout**:
a style the same handler just wrote shows from the next frame, where a browser
lays out to answer. An element under `display: none` (or one that is
`display: contents`) answers a zero rect; a text node, or an element not in the
document, answers `None`. `get_layout_bounds()` is a different question — the
box relative to its parent, as laid out — and `bounds_signal()` is the reactive
one, refreshed after each desktop layout and, in a browser, in the frame after
anything that can move the element.

`NodeHandle::viewport_size()` answers the viewport's size in the same frame —
the box a `position: fixed; inset: 0` element fills — for code that keeps
something on screen (desktop: the last layout's; web:
`documentElement.clientWidth/clientHeight`; `None` before a first layout).
`NodeHandle::viewport_signal()` is its reactive twin, as `bounds_signal()` is
`bounding_rect()`'s (#3662): a `Signal<(f32, f32)>` that changes when the
viewport does, published after each desktop layout and, in a browser, in the
frame after a resize. It starts at `viewport_size()` (`(0, 0)` without one), is
shared by every call in one owner, and stops being published when its owner is
disposed or its document goes (a closed window, an unmounted web root). In a browser it follows a page scrollbar appearing or going too
(#3675).
`NodeHandle::scroll_size_signal()` is the reactive `(scroll_width(),
scroll_height())` of an element (#3675), published with its bounds signals: it
wakes when what the element holds changes extent inside a box that keeps its
size (content running past a fixed width, or growing behind a `max-height`),
which a `bounds_signal()` cannot see.
`NodeHandle::client_size_signal()` is the reactive `(client_width(),
client_height())` (#4021), published with them too: it also wakes when only the
room inside the box changes (a thicker border under `box-sizing: border-box`, a
browser's classic scrollbar).
`NodeHandle::computed_rtl_signal()` is the reactive `computed_rtl()` (#3735):
whether the element's computed `direction` is `rtl`, published with its bounds
signals and waking only when the direction flips, whether or not anything moved
on screen. It starts at the direction the element has now, or left to right
before its first style pass (desktop) or while it is detached (web). In a
browser a flip is seen after a DOM write (a `dir` or class flipped, a `<style>`
edited) or a window resize; one made only through the CSSOM (`insertRule`,
`adoptedStyleSheets`) waits for the next.
`NodeHandle::layout_pending()` says whether what `bounding_rect()` answers is
already out of date: `true` on desktop after a write the next layout has not
seen, always `false` in a browser.

### Where an element is laid out: `layout_box_in(container)`

`NodeHandle::layout_box_in(&container)` answers an element's border box as
**laid out**, before any `transform` on it or its ancestors, in the
container's padding-box frame (`(0, 0)` is the container's padding edge, so
its border does not count, nor does how far it is scrolled). It is the question
`bounding_rect()` cannot answer once something is drawn moved: a list whose
items are shifted by a `translate` still lays them out where they were, and
this says where. On the web it sums `offsetLeft`/`offsetTop` up the
`offsetParent` chain (adding each intermediate parent's border,
`clientLeft`/`clientTop`), and desktop answers the same from its layout.

It is `None` unless the container is on the element's `offsetParent` chain,
on both hosts alike: the container must be positioned (`relative`,
`absolute`, `sticky`, `fixed`), or a containing block for absolutes another
way, or the `<body>`, or a `<td>`/`<th>`/`<table>` around a static element.
The other ways, as Chrome and Firefox both answer them and rinch too: a
`transform`, `filter`, `backdrop-filter` or `perspective` other than `none`
(an identity transform and `filter: blur(0)` included), `contain: paint`,
`layout`, `strict` or `content`, and a `will-change` naming `transform`,
`filter`, `perspective`, `backdrop-filter`, `contain` or `position`.
`opacity`, `isolation`, `clip-path`, `overflow`, `z-index`, `container-type`
and `contain: size` do not make one. The browsers also count `translate`,
`rotate`, `scale`, `offset-path`, `transform-style: preserve-3d` and
`content-visibility`, which rinch does not implement. It is
also `None` for an element that is `position: fixed` itself (its offset
parent is none), one not rendered (`display: none` on it or an ancestor,
`display: contents`), and one with no layout yet. The values are **whole
pixels** on both hosts, each step up the chain rounded on its own as a
browser rounds `offsetLeft`: half up, so a box 8.25px in answers 8 and one
8.5px in answers 9 (a box 0.5px left of its parent answers 0 in Chrome and
on desktop, -1 in Firefox, which rounds a negative half away from zero).
Chrome quantizes layout to 1/64 px before rounding while desktop rounds its
`f32` layout, so within 1/64 px of a tie the two can differ by a pixel.
Where the pixel grid matters to more than layout, use `bounding_rect()`.

## Fragments

Use empty braces to group multiple elements without a wrapper:

```rust
rsx! {
    div {
        // Multiple children without extra wrapper
        span { "First" }
        span { "Second" }
    }
}
```

## Text Content

Text can be included directly in elements:

```rust
rsx! {
    p { "This is text content" }
    span { "Multiple " "strings " "concatenated" }
}
```

## Expressions

Rust expressions can be embedded in curly braces:

```rust
let name = "World";
let count = 42;

rsx! {
    p { "Hello, " {name} "!" }
    p { "Count: " {count} }
}
```

### Lists of nodes, and SVG

A `Vec<NodeHandle>` or `Option<NodeHandle>` in braces is inserted into its
parent element as it is: each node of the list in order, the node of a `Some`,
nothing for `None` or an empty list. No element is put around them, so
`ul { {items} }` is `ul > li` and a `:first-child` or `ul > li` rule sees the
items themselves.

```rust
let lines: Vec<NodeHandle> = [25, 50, 75]
    .iter()
    .map(|y| rsx! { line { x1: "0", x2: "100", y1: {y.to_string()}, y2: {y.to_string()}, stroke: "red" } })
    .collect();
let marker: Option<NodeHandle> = Some(rsx! { circle { cx: "50", cy: "50", r: "10", fill: "blue" } });
let show = Signal::new(true);

rsx! {
    svg { viewBox: "0 0 100 100", style: "width: 200px; height: 200px",
        {lines}
        {marker}
        if show.get() {
            line { x1: "0", y1: "0", x2: "100", y2: "100", stroke: "green" }
            line { x1: "100", y1: "0", x2: "0", y2: "100", stroke: "green" }
        }
    }
}
```

Where several nodes have to travel as one — a branch of an `if` or `match` or
a `for` row with more than one child, control flow at the root of an `rsx!` or
a component, a list that is a branch's only child — rinch groups them in a
wrapper that suits the place it lands: an SVG `<g>` inside an `<svg>`, and
`<div style="display:contents">` in HTML, including the HTML inside a
`<foreignObject>`. Neither changes how its children lay out or paint. (Until
#3274 the wrapper was always the `div`, which SVG does not draw, so shapes
added these ways were missing.)

Children you hand to a component are built before the component places them,
so a multi-child branch written there gets the HTML wrapper; inside an `<svg>`
give such a branch one root, such as a `g { … }`. A list handed to a component
also stays **one** of its children (a wrapper holding the list), because a
component may read its children by position: in `ContextMenu { {target} … }`
the first child is the target.

## Reactive Expressions

For fine-grained reactivity, use **closure syntax** `{|| expr}` to create expressions that automatically update when signals change. Without the closure, values are captured once at initial render and never update.

### Static vs Reactive

```rust
let count = Signal::new(0);

rsx! {
    // ❌ STATIC: Captured once, never updates
    p { "Count: " {count.get()} }

    // ✅ REACTIVE: Creates an effect, updates when count changes
    p { "Count: " {|| count.get().to_string()} }
}
```

### Reactive Text

Wrap dynamic text in a closure to make it reactive:

```rust
let name = Signal::new("World".to_string());
let count = Signal::new(0);

rsx! {
    // Simple reactive text
    h1 { "Hello, " {|| name.get()} "!" }

    // Reactive with formatting
    p { {|| format!("You clicked {} times", count.get())} }

    // Conditional text
    p { {|| if count.get() > 10 { "Many clicks!" } else { "Keep clicking" }} }
}
```

A reactive closure (text, an attribute, `style:`, `class:` or a style
shorthand) may return any `Display` type, not only a `String`. rinch formats
it into a reused buffer, so returning a number, a `&'static str` or a type of
your own whose `Display` writes the value directly costs no allocation to
format; `format!` and `to_string()` in the closure build a `String` each time.
(Storing a changed value can still allocate inside the document.) A value
that formats straight from a signal:

```rust
struct Points(u32);
impl std::fmt::Display for Points {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for x in 0..100u32 {
            write!(f, "{x},{} ", 50 + (x + self.0) % 20)?;
        }
        Ok(())
    }
}

rsx! {
    svg { viewBox: "0 0 100 100",
        polyline { fill: "none", stroke: "red", points: {move || Points(t.get())} }
    }
}
```

### Reactive Styles

Style attributes can also be reactive:

```rust
let progress = Signal::new(50);
let is_active = Signal::new(false);

rsx! {
    // Reactive width
    div {
        class: "progress-bar",
        style: {|| format!("width: {}%", progress.get())}
    }

    // Multiple reactive style properties
    div {
        style: {|| format!(
            "background: {}; opacity: {}",
            if is_active.get() { "blue" } else { "gray" },
            if is_active.get() { "1" } else { "0.5" }
        )}
    }
}
```

### Reactive Classes

Dynamically change CSS classes based on state:

```rust
let is_selected = Signal::new(false);
let variant = Signal::new("primary");

rsx! {
    // Conditional class
    div {
        class: {|| if is_selected.get() { "item selected" } else { "item" }}
    }

    // Dynamic class from state
    button {
        class: {|| format!("btn btn-{}", variant.get())}
    }
}
```

### Important: Closure Must Be the Direct Expression

The `{|| ...}` pattern requires the closure to be the **direct expression** inside the braces. Block expressions with setup code now work:

```rust
let count = Signal::new(0);

rsx! {
    // ✅ CORRECT: Closure is the direct expression
    div { style: {|| format!("width: {}px", count.get() * 10)} }

    // ✅ CORRECT: Block with setup + final closure — works!
    div { style: {
        let multiplier = 10;
        move || format!("width: {}px", count.get() * multiplier)
    }}

    // ✅ CORRECT: Compute inside the closure
    div { style: {move || {
        let multiplier = 10;
        format!("width: {}px", count.get() * multiplier)
    }}}
}
```

You can compute intermediate values **outside** the RSX, **inside** the closure body, or in a setup block before the closure.

### Why Closures?

Rust macros operate on syntax, not types. The macro cannot distinguish between:
- `signal.get()` - reading reactive state
- `hashmap.get("key")` - reading a regular value

The closure `{|| ...}` explicitly marks the expression as reactive, telling Rinch to:
1. Create an Effect that wraps this expression
2. Track which signals are read inside the closure
3. Re-run and update the DOM when those signals change

This approach has benefits:
- **Zero runtime overhead** for static content
- **Clear intent** - you know exactly what's reactive
- **Works with Rust's ownership** - closures capture values correctly

### What Supports Reactive Expressions?

| Context | Fine-Grained? | Notes |
|---------|---------------|-------|
| Text content | ✅ Yes | `{|| expr}` creates reactive span |
| `style` attribute | ✅ Yes | Updates specific element's style |
| `class` attribute | ✅ Yes | Updates specific element's class |
| Portal content | ✅ Yes | Content inside portals is reactive |
| `if`/`else` blocks | ✅ Yes | Native reactive conditional rendering |
| `for` loops | ✅ Yes | Native reactive list rendering with keyed reconciliation |
| `match` blocks | ✅ Yes | Native reactive multi-branch rendering |
| `.iter().map()` | ❌ Built once | A `Vec` child of an element goes in bare, one node after another (see [Lists of nodes](#lists-of-nodes-and-svg)); use `for` to update it |
| Window/Menu | N/A | Native OS elements, not DOM |

## Control Flow

Rinch supports native Rust control flow directly in RSX. All control flow is **always reactive** — the conditions, iterators, and scrutinees are automatically wrapped in closures and tracked by Effects. When the underlying signals change, only the affected branches are updated.

### `if` / `else`

Write standard Rust `if`/`else` directly in RSX:

```rust
let visible = Signal::new(true);
let count = Signal::new(5);

rsx! {
    div {
        // Simple if
        if visible.get() {
            p { "I'm visible!" }
        }

        // if/else
        if count.get() > 10 {
            p { "Big number!" }
        } else {
            p { "Small number" }
        }

        // if/else if/else
        if count.get() > 100 {
            p { "Huge" }
        } else if count.get() > 10 {
            p { "Big" }
        } else {
            p { "Small" }
        }
    }
}
```

#### Showing a subtree you built earlier

A branch body does not have to build fresh markup. It may yield a `NodeHandle`
you built once outside the `if`, and toggling the condition then moves that same
subtree in and out of the page rather than rebuilding it:

```rust
let panel = heavy_panel(__scope);   // built once
let open = Signal::new(false);

rsx! {
    div {
        if open.get() {
            {panel.clone()}
        }
    }
}
```

The subtree keeps its identity across every toggle: its DOM nodes, any state
inside them, and anything else holding a handle into it all survive being
hidden. That is guaranteed on **both** backends — issue #719 was a period during
which `rinch-web` lost the subtree on the first hide, silently, while desktop
kept it.

**The subtree is kept wherever it sits in the branch's markup**, including
nested inside something the branch builds itself —
`if open.get() { div { {panel.clone()} } }` — which used to throw it away with
the wrapper (issue #732). The wrapper `div` is the branch's own and is rebuilt
on every show and discarded on every hide as usual; `panel` is detached rather
than discarded along with it, and the next show puts the same `panel` back
inside a fresh wrapper.

What counts as "built by the branch" is anything minted through the branch's
`RenderScope` or through a scope created on its behalf — a `for`'s rows, a
nested `if`, a component, a `List` patching a late row — and anything minted
by raw document access under such a node (an `Editor`'s blocks, raw HTML). If
your own code builds nodes through a separate `RenderScope` that belong to the
branch and go with it (an observer patching rows, a timer adding to the
branch's markup), create it with
`RenderScope::with_parent(doc, node, Some(scope.id()))`, naming the branch's
scope. Content that must **outlive** the branch — a cache you show again later
— must not name it: build it with `RenderScope::new`, or outside the branch,
and it is only ever detached. A `RenderScope::new` placed inside a branch's
markup belongs to no branch, so a hide only detaches its nodes; if nothing
shows them again they are never reclaimed.

#### A cache filled from inside a `for`

An `if` can be handed a panel that was built before it. A `for` row usually
cannot: the row's subtree depends on the item, so a cache of rows is filled
*inside* the row's body, the first time each key is seen. Everything built
through the scope the body is given belongs to the row — its nodes are discarded
when the key leaves the list, and its effects, signals and event handlers are
disposed — so a row cached that way is gone the next time its key appears
(issue #733). On `rinch-web` nothing is shown for it; on desktop the nodes come
back and their reactive bindings do not.

Build a cached row with **`scope.build_cached(..)`** instead, and keep the
`Cached` it returns:

```rust
type TabCache = Rc<RefCell<HashMap<u32, Cached>>>;

/// Hand back the cached tab, or build it once and keep the entry.
fn cached_tab(scope: &mut RenderScope, cache: &TabCache, id: u32) -> NodeHandle {
    if let Some(hit) = cache.borrow().get(&id) {
        return hit.node();
    }
    let entry = scope.build_cached(|__scope| rsx! {
        article { {expensive_tab(__scope, id)} }
    });
    let tab = entry.node();
    cache.borrow_mut().insert(id, entry);
    tab
}

#[component]
fn tab_strip(open_tabs: Signal<Vec<u32>>) -> NodeHandle {
    // When the strip unmounts the cache drops, and every entry with it.
    let cache = TabCache::default();
    rsx! {
        div {
            for id in open_tabs.get() {
                {cached_tab(__scope, &cache, id)}
            }
        }
    }
}
```

(This block is compiled and run as
`crates/rinch-macros/tests/it/rsx_for_cache_scope_733.rs`.)

- `scope.build_cached(|__scope| …)` builds through a new scope on the same
  document that belongs to no row and no branch, so nothing the list does
  discards what it builds. That scope also owns every `Signal::new`,
  `Memo::new`, store and event handler created inside, so they outlive the row
  too.
- **A `Cached` is one value that owns the node and everything built with it,
  and dropping it is the eviction** (issue #1454): its effects stop, its
  signals and handlers are freed, its `on_cleanup`s run while the node is still
  live, and then the node is discarded — taken out of the page if it is shown.
  Evicting one entry is `cache.borrow_mut().remove(&id)`; when the component
  that owns the cache unmounts, the map drops and every entry goes with it. A
  key that never comes back holds its row until then. `entry.scope()` hands
  you the entry's scope to add something to it later (an effect, a cleanup)
  that lives and dies with the entry.
- **A cached row is not rebuilt when its item changes.** The body is called
  again for a changed item under the same key and hands the same node back, so
  anything in it that should follow the item has to be reactive.

The same works in an `if` or `match` body whose cache is filled lazily.

`build_cached` is `scope.cache_scope()` (that new scope) plus
`keep.build(|__scope| …)` (run the closure with it as the owner), with the
two results kept together. The pair is still there for code that needs it, and
then the node and the scope are two values you release yourself: dispose the
scope and discard the node to evict. Building through the cache scope's `&mut`
without `build` gives a row whose `Signal::new`s and `onclick`s belonged to
the row that was rendering, and were freed with it — silently. A node left
detached when its scope drops is discarded with it (issue #1508), so dropping
the scope alone and keeping the node for later gives you a dead node.

**What tells you when a cached row was built the wrong way.** When any
`NodeHandle` insertion verb — `append_child`, `insert_before`, `insert_after`,
`replace_with`; every `for`, `if`, `match` and component helper puts its
content in with them — is handed a node that was already discarded, rinch
counts it and emits a `tracing` warning, once per node and for at most 32 nodes
per document (issue #1456). That covers a discarded node nested in fresh
markup — `for t in tabs.get() { div { class: "tab", {cached} } }`, where the
`div` comes back empty — as well as the body's root. Two limits:

- **It is a `tracing` event, and nothing shows it unless a subscriber is
  installed.** The desktop shell installs one; `rinch-web` installs none (issue
  #1455), so a browser app sees it only with a console subscriber of its own
  (the `tracing-wasm` crate is one), and `cargo test` prints it only if the
  test installs one (`tracing_subscriber::fmt().with_test_writer()`). What a
  test can assert on without one is the counter,
  `rinch_core::dom::__retired_insertions()` — `(insertions seen, nodes warned
  about)` on the current thread.
- **Every backend reclaims discarded nodes**: desktop (since #723),
  `rinch-web`, and the `MockDomDocument` your component tests run on. On each
  the row is gone.

So the absence of a warning proves nothing: test a cached list on the mock or
in a browser, not only on desktop, and assert that the row is there.

Two more things to know. The branch's `RenderScope` is disposed on every hide,
so effects *created inside the branch closure* stop; put the reactive wiring in
the same scope as the `panel` binding, not in the closure. And a subtree that is
out of the page is not laid out, so a measurement taken while it is hidden is
stale.

Plain markup in a branch — `if open.get() { p { "hi" } }` — is rebuilt on every
show and thrown away on every hide, which is what you want for anything cheap.

#### `if let`

Pattern matching with `if let` is also supported:

```rust
let current_user = Signal::new(Some("Alice".to_string()));

rsx! {
    div {
        if let Some(name) = current_user.get() {
            p { "Welcome, " {name} "!" }
        } else {
            p { "Please log in" }
        }
    }
}
```

`current_user.set(Some("Bob".into()))` redraws the greeting. A branch whose
pattern **binds a name** follows that value: whenever a reactive value the
scrutinee reads changes and the pattern still matches, the branch is disposed
and built again, so `name` is the new value. A branch that binds nothing —
`Some(_)`, `None`, a plain `if` — is built once each time it is shown, since
nothing in it can be stale. The same rule applies to [`match`
arms](#how-match-works-internally). (Before issue #2105 a binding branch was
rebuilt only when the pattern started or stopped matching, so `Some("Alice")`
→ `Some("Bob")` kept showing Alice.)

What to know about the rebuild:

- **It is a rebuild, not an update.** The branch's own state goes with it:
  focus inside it, its scroll position, the rows of a keyed `for` inside it.
  A branch whose own controls write the value it bound — a form whose inputs
  edit the record it shows, a panel of sliders over the material it shows —
  would be rebuilt on every keystroke or tick, and its control would lose
  focus. Mark such a branch [`#[once]`](#once-build-a-branch-once-per-selection).

- **There is no equality check.** The branch cannot compare old and new values
  (they need be neither `PartialEq` nor `'static`), so it rebuilds whenever
  the scrutinee re-runs, which is whenever a signal it read was written —
  `Signal::set` with an equal value included. To skip equal values, put the
  value behind a `Memo`, whose equality cut-off stops the re-run, or write with
  `Signal::set_if_changed`:

  ```rust
  let user_name = Memo::new(move || session.get().map(|s| s.user_name));
  rsx! {
      if let Some(name) = user_name.get() {   // rebuilt only when the name changes
          p { "Welcome, " {name} "!" }
      }
  }
  ```

  The same goes for a scrutinee that reads more than the value it binds:
  `if let Some(row) = rows.get().get(i).cloned()` rebuilds on any change to
  `rows`; a `Memo` over the row narrows it to changes of that row.

- **Telling a binding from a constant.** `name` binds; `None`, `Mode::Edit`,
  `0`, `_` do not. A bare identifier that starts with an uppercase letter is
  read as a constant or unit variant, as Rust's naming convention has it — the
  macro sees only syntax and cannot tell `Some(N)` binding `N` from `Some(N)`
  matching a `const N`. So an uppercase binding is never rebuilt, exactly as if
  the branch carried `#[once]`. Name bindings in snake_case.
- **Nested branches on one signal** are built once per write: the outer
  branch's rebuild replaces the inner one, which does not also rebuild itself.

#### `#[once]`: build a branch once per selection

`#[once]` before an `if` or a `match` keeps the behaviour rsx had before issue
#2105: each branch is built when it is selected and keeps the value it bound
then, however that value changes while it stays selected. Switching branches
(`Some` → `None`, one arm to another) still rebuilds.

```rust
let draft = Signal::new(Some(Contact::default()));

rsx! {
    #[once]
    if let Some(contact) = draft.get() {
        // The field writes `draft` on every keystroke; without `#[once]` each
        // keystroke would rebuild the branch and the field would lose focus.
        TextInput {
            label: "Name",
            value_fn: move || draft.get().map(|c| c.name).unwrap_or_default(),
            oninput: move |v: String| draft.update(|d| if let Some(d) = d { d.name = v }),
        }
        p { "Contact #" {contact.id.to_string()} }   // read once: the id does not change
    }
}
```

- On an `if`, `#[once]` covers the whole `else if` chain.
- On a `match`, it covers every arm. It can also go on **one arm**, which is
  useful when only one arm holds a form:

  ```rust
  match mode.get() {
      #[once]
      Mode::Editing(draft) => { EditForm { draft } },   // its inputs write `mode`
      Mode::Viewing(item) => { ItemView { item } },     // follows `item`
  }
  ```

- Inside a `#[once]` branch, read anything that changes through a reactive
  closure (`{|| …}`, `value_fn`), not through the binding: the binding is the
  value at the time the branch was built.
- `#[once]` is the only attribute rsx accepts there; on an element, or with
  another name, it is a compile error.

#### How `if` works internally

The `if` block desugars to `show_dom()` — the same runtime function used by the `Show` component. The condition is auto-wrapped in a `move || { ... }` closure, creating an Effect that watches the signals read inside it. When the condition changes:

1. The old branch's scope is disposed (cleaning up nested effects)
2. Old DOM nodes are removed
3. New branch content is rendered with a fresh scope

#### Braces around control flow

A brace in child position is transparent to control flow: `{ match x { … } }`
renders the same reactive `match_dom` as `match x { … }`, and the same goes for
`if` and `for`, at any depth — including a braced `match` arm body,
`_ => { if … }`.

That is worth stating because the two used to differ, silently. A braced
construct was parsed as a plain Rust expression and evaluated **once**, so it
kept whichever branch was true when it mounted and never changed again — one
brace apart from a fully reactive twin, with no diagnostic (issue #221).

Braced control flow whose bodies are *not* rsx cannot be made reactive — there is
no markup for the runtime to swap — so it is a compile error now instead of a
silent freeze:

```rust
// error: `match` wrapped in braces renders once and never updates
{ match selected.get() {
    Some(p) => rsx! { div { {p.name.clone()} } },
    None => rsx! { div { "—" } },
} }
```

The message names both ways out, because which one is right depends on what you
meant. For reactive **markup**, drop the braces and write each arm as rsx rather
than as a nested `rsx!` invocation:

```rust
match selected.get() {
    Some(p) => div { {p.name.clone()} },
    None => div { "—" },
}
```

For a reactive **value**, wrap the whole thing in a closure — the reactive
expression form from earlier in this guide:

```rust
{|| match selected.get() {
    Some(p) => p.name.clone(),
    None => "—".to_string(),
}}
```

Everything else in braces is untouched: an expression (`{ count.to_string() }`),
a reactive closure (`{|| count.get()}`) and a call (`{ section(__scope) }`) never
begin with a control-flow keyword, so they are the expressions they always were.

#### Capturing the same value in more than one branch

Every closure RSX builds is a `move` closure — a branch, a `match` arm, a
per-item view, a reactive binding's effect, an event handler — and `show_dom`
takes the then branch **and** the else branch, so both are *constructed*
whichever way the condition comes out. A non-`Copy` value named by two of them
would be moved twice.

The macro handles that for you. At each construction site it emits a shadow
clone of what that site shares with a sibling site, or reaches for from outside
a body that re-runs. So this compiles, and `label` is still yours afterwards:

```rust
let label = String::from("hello");

rsx! {
    div {
        if label.is_empty() {
            p { "empty" }
        } else {
            p { {label.clone()} }
        }
        Text { {label.clone()} }
    }
}
```

**What is not cloned.** A value only one site names is moved, exactly as before,
so a type that isn't `Clone` keeps working where it always did. A value bound
*inside* a repeating body — a `let` at the top of a branch — is a fresh local on
every run and is never cloned. `Signal` and `Memo` are `Copy`, so where a shadow
does fall on one it is a copy, not an allocation.

**Names that are not variables** (#3585). The macro sees only syntax, so it
takes a lowercase name for a variable unless it can see otherwise. It can see a
`static`, `const` or `fn` written in a block of the closure itself, and
a `macro_rules!` there that reuses a std macro's name (`format!`, `vec!`, …);
a std-named macro whose arguments std's own macro would reject (`format!(a,
b)`, with no format string first) is not read either. A **lowercase `static`
declared outside the `rsx!`** is out of its sight: named by a `move` closure the
macro shadows, it is taken for a variable and the shadow fails (E0530, "let
bindings cannot shadow statics"). Name statics in `UPPER_CASE`, as the
`non_upper_case_globals` lint already asks, and the macro leaves them alone.

**The `for` item, named by two sites of one row** (#3127). Within one run of a
`for` body, a reactive attribute's effect and a `move` handler (or a nested
`if`, or a component's `move` handler prop) that name overlapping parts of the
item would each move them. The macro gives every such site but the first a
clone of the item binding, made at the top of the row before any of your `let`s
run:

```rust
for chip in chips.get() {
    button {
        key: chip.id,
        aria-label: format!("Remove {}", chip.name),
        onclick: move || announce.set(format!("Removed {}", chip.name)),
        "x"
    }
}
```

Sites naming disjoint fields (`chip.id` in one, `chip.name` in the other) clone
nothing. The clone is of the whole binding, so an item that is a reference
(`&'static Row`) stays the same reference: a `Cell` behind it is shared and a
borrow through it keeps its lifetime. It costs one clone of the item per extra
site per row, also where the shared part is a `Copy` field that compiled before.

A plain item (`for chip in …`) or a tuple pattern (`for (id, name) in …`) is
cloned binding by binding. Any other pattern (`for Row { id, name } in …`) is
handled through the item: the row takes the item whole, clones it, and
destructures the item and the clone with your pattern, so a field binding need
not be `Clone` itself. A `mut` binding is never cloned. **These still need a
manual clone**, as a leading `let` of the body:

- a `let` in the body that rebinds an item name, which hides the item from the
  sites after it (for a struct pattern, any of its names);
- a **field** of the item named only inside a macro by a site in a nested
  `if`, `match` or `for`, or by a reactive `move` closure
  (`{move || format!("{}", chip.name)}`): an E0507. The macro reads the
  arguments of std's `format!`-family macros, `dbg!`, `vec!` and `matches!`,
  and clones a value named there whole (`format!("{:?}", chip)`,
  `format!("{chip:?}")`), but not one named through a field, since cloning the
  whole value could break code where only a `Copy` field was taken;
- a site the analysis cannot read (inside a closure inside a macro's body that
  does not parse as expressions).

```rust
for chip in chips.get() {
    let name = chip.name.clone();
    div {
        key: chip.id,
        if show.get() {
            button { onclick: move || announce.set(format!("Removed {name}")), "x" }
        }
    }
}
```

**What still needs a manual `.clone()`.** The analysis is lexical: it cannot see
a value hidden inside a macro (`format!("{}", label)` hides `label` from it), and
it compares sites within one construct — two separate `if` blocks that both name
one `String` still need one of them to clone. When rustc does report an E0382 or
E0507 from inside `rsx!`, the fix is the ordinary one: give the site that
complains its own clone.

### `for` loops

Write standard `for..in` loops directly in RSX:

```rust
let todos = Signal::new(vec![
    Todo { id: 1, name: "Buy groceries".into() },
    Todo { id: 2, name: "Write code".into() },
    Todo { id: 3, name: "Take a walk".into() },
]);

rsx! {
    div {
        for todo in todos.get() {
            div { key: todo.id, {todo.name.clone()} }
        }
    }
}
```

#### Keys

Use `key:` on the first child element or component to enable efficient keyed reconciliation. When the list changes, a row whose key and item are both unchanged is kept, a reordered row is moved, and only new and removed items build or drop rows. A row whose key is unchanged but whose item changed (by `PartialEq`) is **rendered again** with the new item, which drops its per-row state and anything it owns, such as a `Window`'s window. To keep such a row, make the item only what decides the row (its id) and read the rest reactively inside it (`for id in output_ids()` with `output(id)` inside, for a window per monitor):

```rust
for item in items.get() {
    div { key: item.id,
        span { {item.name.clone()} }
    }
}
```

`key:` also works on components — place it on the component tag directly:

```rust
for item in items.get() {
    TodoRow { key: item.id, label: item.name.clone() }
}
```

If no `key:` prop is provided, items are keyed by the `Debug` representation of
what the loop pattern binds (fallback): the item for `for item in …`, the tuple
of bound names for a destructuring pattern. So `for Chip { id, .. } in rows` is
keyed by `id` and `Chip` need not implement `Debug`, and `for _ in 0..3` works
too (every row's key is `()`, and repeats are kept, see below).

**Keys must be unique within one list.** The whole reconcile rests on one key
naming one item and one DOM node, so a repeat used to leave a row that rendered,
swallowed clicks and never updated again (issue #185). What a repeat *means*
depends on who chose the key:

| | Rule |
|---|---|
| **You wrote `key:`** | A repeat is a mistake in your key. The repeat is **not rendered** and a warning is logged — the first occurrence wins, the same rule React applies to duplicate `key` props. |
| **No `key:`** | The framework fabricated the key from `format!("{:?}", item)`, so a repeated *value* is not your mistake. Rinch makes the fabricated key unique by its occurrence ordinal instead: **every row renders**. |

So `for tag in ["rust", "rust", "gui"]` renders three rows, and
`for n in vec![1, 1, 2]` renders three rows. Reordering such a list still moves
rows rather than rebuilding them, because the ordinal follows the *value*, not
the position.

The one thing the fallback cannot give you is stable identity across an *edit*:
if the first `"rust"` is deleted, the second one inherits its key and its DOM
node. Where rows carry per-row state, give them a real `key:`:

```rust
for (i, n) in numbers.get().into_iter().enumerate() {
    div { key: i, {n.to_string()} }
}
```

Prefer a stable per-row id where the data has one. An index key makes identity
follow *position*, so inserting or removing anywhere but the end re-renders every
row after the change — correct, but it gives up the reconciliation the keys are
there for. Reach for the index only when the rows genuinely have nothing else to
distinguish them.

#### How `for` works internally

The `for` loop desugars to `for_each_dom_typed()`, which:

1. Wraps the iterator in a `move || { ... }` closure (making it reactive)
2. Creates a `<!-- for -->` comment marker in the DOM
3. Evaluates the collection and renders initial items
4. Creates an Effect that watches the collection
5. When the collection changes, uses LIS-based keyed reconciliation (`diff_keyed()`) to compute minimal DOM operations: insert new items, remove deleted items, and reposition moved items
6. For surviving items (same key), compares data via `PartialEq` — only re-renders items whose data actually changed

The loop variable is **owned** (`T`, not `&T`), so you can capture it directly in `move` closures. `let` bindings before the element are available in the `key:` expression too:

```rust
for todo in todos.get() {
    let id = todo.id;
    div { key: id,
        {todo.name.clone()}
        button {
            onclick: move || todos.update(|t| t.retain(|t| t.id != id)),
            "Delete"
        }
    }
}
```

A binding counts as used if **either** the `key:` expression or the body reads it, so an item
used only as a key (`for id in ids { span { key: id, "row" } }`) does not warn `unused variable`,
and neither does an `if let` or `match` binding its branch reads. A binding nothing reads still
warns, at your pattern. (For a `for` loop the check is by name, so a binding that both the key
and the body merely *spell* — as a path segment or a struct-literal field name, say — can go
unreported.)

**Note:** The item type must implement `Clone + PartialEq + 'static` for `for` loops to work. This enables efficient data comparison for selective re-rendering.

#### Reactivity in for Loops

The `for` loop expression itself is reactive — it reads a Signal, which creates an Effect. When that Signal changes, the loop re-evaluates and reconciles the list. Items whose data changed (per `PartialEq`) get their component **re-created** with fresh props. This means the component function runs again with the new values.

Because of this, **closures on plain props inside for-loop components are unnecessary** — the whole function runs again with new values when the item changes. Closures *are* needed for per-item Signals created with `Signal::new()` inside the loop body, since those change independently of the list data.

```rust
// Props are plain values from the for loop — no closure needed
#[component]
pub fn TodoItem(label: String, completed: bool) -> NodeHandle {
    // ❌ Unnecessary: `completed` is a plain bool, not a Signal.
    // The closure captures it once, but the component is re-created
    // with a fresh `completed` value when the item data changes anyway.
    rsx! { Text { style: {|| if completed { "text-decoration: line-through" } else { "" }} } }

    // ✅ Simpler: just use the value directly
    rsx! { Text { style: if completed { "text-decoration: line-through" } else { "" } } }
}

// Per-item Signal — closure IS needed
for todo in todos.get() {
    let editing = Signal::new(false);  // Per-item state
    div { key: todo.id,
        // ✅ Closure needed: `editing` is a Signal that changes independently
        span { style: {|| if editing.get() { "outline: 1px solid blue" } else { "" }} }
    }
}
```

**Rule of thumb:** If the value comes from a Signal (`.get()`), use a closure. If it comes from the `for` loop variable (a plain value), just use it directly.

#### Filtering and Transforming Collections

You can filter, map, and transform the collection inline in the `for` expression. The entire expression is wrapped in a reactive closure by the macro, so all Signals read inside it are tracked:

```rust
let todos = Signal::new(vec![/* ... */]);
let filter = Signal::new(Filter::All);

rsx! {
    div {
        // Filter the collection inline — .filter(), .map(), .collect() all work
        for todo in todos.get().into_iter().filter(|t| {
            match filter.get() {
                Filter::All => true,
                Filter::Active => !t.completed,
                Filter::Completed => t.completed,
            }
        }).collect::<Vec<_>>() {
            TodoItem { key: todo.id, label: todo.text.clone() }
        }
    }
}
```

Both `todos` and `filter` are tracked — the loop re-evaluates when either Signal changes. Any iterator chain that produces a `Vec<T>` (where `T: Clone + PartialEq + 'static`) works.

### `match`

Write standard Rust `match` directly in RSX:

```rust
let tab = Signal::new(0);

rsx! {
    div {
        match tab.get() {
            0 => div { "Home page" },
            1 => div { "About page" },
            2 => div { "Settings page" },
            _ => div { "Page not found" },
        }
    }
}
```

#### Match with pattern bindings

Patterns that bind variables work — each arm re-evaluates the scrutinee to extract the bound values,
and an arm that binds is rebuilt when the value changes while the arm still matches, so
`Ok("Hello")` → `Ok("Bye")` redraws (see [`if let`](#if-let) for what a rebuild costs):

```rust
let result = Signal::new(Ok::<String, String>("Hello".into()));

rsx! {
    div {
        match result.get() {
            Ok(value) => p { "Success: " {value} },
            Err(msg) => p { class: "error", "Error: " {msg} },
        }
    }
}
```

#### Match with guards

Guard expressions are supported:

```rust
match score.get() {
    n if n >= 90 => div { "A" },
    n if n >= 80 => div { "B" },
    n if n >= 70 => div { "C" },
    _ => div { "F" },
}
```

#### Several nodes in one arm

An arm body in braces can hold several nodes, as an `if` or `for` body can —
they are rendered together as the arm:

```rust
match tab.get() {
    0 => { h2 { "Home" } p { "Welcome back." } },
    1 => { let n = count.get(); b { {n.to_string()} } " items" },
    2 => { Badge { "new" } Badge { "beta" } },
    _ => { overview_section(__scope) },   // one expression, as always
}
```

What the braces hold is decided by how they **start**:

- `let` always starts rsx nodes.
- An element or component (`div {`, `Card {`), a string literal, `if`/`for`/
  `match`, or an interpolation `{ … }` starts rsx nodes **when more nodes follow
  it**: `{ {label} span { "!" } }`, `{ if open.get() { "▾" } span { "Menu" } }`.
- An element, component or string literal on its own is that one node.
- Anything else is a single Rust expression, as it always was: a call, a
  variable, a closure, and a method called on a literal or on a struct
  (`{ "a".to_string() }`, `{ if a { "x" } else { "y" } .len() }`). So
  `{ overview_section(__scope) }`, `{ panel.clone() }` and
  `{|| count.get().to_string()}` are unchanged. Lone control flow in braces is
  the transparent brace described under
  [Braces around control flow](#braces-around-control-flow).

(Until issue #395 only a body starting with `let` could hold more than one node.)
A mistake inside a multi-node arm is reported by the rsx parser, at the
mistake, like one in any other rsx body — including one inside a leading
`if`/`for`/`match` when another node follows it. (Finding that following node
after a head that failed to parse is a token-level heuristic: a condition that
itself holds braces, such as `if let Foo { a } = x`, can defeat it and leave you
with the single-node error instead.) A lone braced `if`/`for`/`match` whose
bodies are not rsx still gets the "renders once" error described under
[Braces around control flow](#braces-around-control-flow).

One consequence: `{ Point { x: 1 } }` in an arm is a component named `Point`,
exactly as `Point { x: 1 }` unbraced is, not a Rust struct literal. A struct
literal that cannot be an element — shorthand fields (`{ Foo { a } }`), a `..`
base (`{ Foo { ..Default::default() } }`), or one with a method called on it
(`{ Point { x: 1 }.into_node(__scope) }`) — stays an expression, and so does a
path such as `geom::Point { x: 1 }`, which is not an element name.

#### How `match` works internally

The `match` block desugars to `match_dom()`, which generalizes `show_dom()` to N branches. A discriminant closure returns the index of the active branch (0, 1, 2, ...). When the discriminant changes, the old branch is disposed and the new branch is rendered.

An arm whose pattern binds a name (`Some(n) => …`, `Msg::Text(body) => …`) is
also rebuilt when the discriminant re-runs and picks the same arm again, so it
always shows the current value; that desugars to `match_dom_rebinding()`, and
an `if let` that binds desugars to `show_dom_rebinding()`. Arms that bind
nothing (`0 =>`, `Tab::About =>`, `None =>`, `_ =>`) are built once per
selection. The [`if let`](#if-let) section above lists what a rebuild costs and
how a `Memo` scrutinee avoids rebuilding for an equal value.

### Programmatic Conditional Rendering (show_dom)

For cases requiring explicit control (e.g., lazy evaluation of children that contain hooks), use `show_dom()` directly:

```rust
show_dom(
    __scope,
    &parent,
    move || visible.get(),           // Condition closure
    |scope| {                        // Then branch
        let div = scope.create_element("div");
        div.set_text("Visible!");
        div
    },
    Some(|scope| {                   // Else branch (optional)
        let div = scope.create_element("div");
        div.set_text("Hidden");
        div
    }),
)
```

### Programmatic List Rendering (for_each_dom_typed)

For cases requiring the raw list API, use `for_each_dom_typed()` directly:

```rust
for_each_dom_typed(
    __scope,
    &parent,
    move || todos.get().into_iter().collect::<Vec<_>>(),
    |todo| todo.id.to_string(),
    |todo, __child_scope| {
        let __scope = __child_scope;
        rsx! { div { {todo.name.clone()} } }
    },
)
```

### Long lists (virtual_list)

`virtual_list` keeps only the rows in view in the DOM, for lists of any length whose rows all have one height:

```rust
div { style: "height: 400px",
    {virtual_list(
        __scope,
        36.0,                     // every row's height in pixels
        items,                    // a Signal<Vec<T>>, or a closure returning a Vec
        |item: &Item| item.id,    // a unique key
        5,                        // extra rows built above and below the view
        |item: Item, __scope: &mut RenderScope| rsx! {
            div { style: "height: 36px", {item.name} }
        },
    )}
}
```

The list fills its parent's height and scrolls inside it. It follows that height by itself: when the window is resized, a splitter dragged or a hidden panel shown again, the rows now in view are built and the others are left as they are. While hidden it keeps the rows it had. In a parent with no height of its own the list is as tall as all its rows, and builds those inside the window as whatever is around it scrolls.

### How Keyed Reconciliation Works

When the list changes, `for` uses the LIS (Longest Increasing Subsequence) algorithm to find the minimum DOM operations:

```rust
// Before: ["a", "b", "c", "d"]
// After:  ["b", "e", "c", "a"]

// Operations:
// - Remove "d"
// - Insert "e" at index 1
// - Move "a" to index 3
// - Items "b" and "c" stay in place (part of LIS)
```

Inserts and moves are applied left to right in the new list's order, each one
placed directly after the row the new list puts before it. So the rows always
end up in exactly the new list's order, however many moved and arrived in one
update.

This means:
- **Unchanged items** keep their DOM nodes (no re-render)
- **Moved items** are repositioned in DOM (no re-create)
- **Changed items** are re-rendered if their data differs (via `PartialEq`)
- **Internal state** (signals, effects) is preserved for unchanged items
- **Only new items** trigger component initialization

> **Note:** The loop variable is owned (`T`, not `&T`), so you can capture it directly in `move` closures without manual field extraction.

## Event Handlers

Events use the `onevent: handler` syntax:

```rust
// Inside a #[component] function:
let count = Signal::new(0);

rsx! {
    button {
        onclick: move || count.update(|n| *n += 1),
        "Increment"
    }
}
```

## Sharing Event Handlers

You can extract event handlers into variables and reuse them across multiple elements. This is especially useful when a button and a text input should trigger the same action:

```rust
let input_text = Signal::new(String::new());
let todos = Signal::new(Vec::<String>::new());

// Extract shared logic into a closure
let add_todo = move || {
    let text = input_text.get();
    if !text.trim().is_empty() {
        todos.update(|t| t.push(text.trim().to_string()));
        input_text.set(String::new());
    }
};

rsx! {
    // Both TextInput (on Enter) and Button (on click) use the same handler
    TextInput {
        value_fn: move || input_text.get(),
        oninput: move |value: String| input_text.set(value),
        onsubmit: add_todo,
    }
    Button { onclick: add_todo, "Add" }
}
```

This works because `Signal` implements `Copy`, so closures capturing signals can be used in multiple places without `.clone()`.

## Style Shorthands

The `rsx!` macro supports CSS shorthand props on both HTML elements and components. Shorthands expand to `set_style()` calls that merge with existing styles.

Spacing scale values (`xs`, `sm`, `md`, `lg`, `xl`) auto-resolve to `var(--rinch-spacing-{value})`.
On a positioned element the `top`/`right`/`bottom`/`left` shorthands accept any CSS length — `px`, `%`, `em`, `var()`, `calc()` — not just the spacing scale. A `calc()` mixing `%` with a length (`calc(50% - 10px)`) resolves correctly on desktop too (#278) — for insets, sizes, margins, padding, gaps, transforms and border radii alike. One named limitation: a non-affine `calc()` (a `min()`/`max()`/`clamp()` with a percentage inside) resolves as its large-container linearization on desktop rather than tracking the breakpoint.

### Available Shorthands

| Shorthand | CSS Property | Shorthand | CSS Property |
|-----------|-------------|-----------|-------------|
| `w` | `width` | `m` | `margin` |
| `h` | `height` | `mt` | `margin-top` |
| `miw` | `min-width` | `mb` | `margin-bottom` |
| `maw` | `max-width` | `ml` | `margin-left` |
| `mih` | `min-height` | `mr` | `margin-right` |
| `mah` | `max-height` | `mx` | `margin-left` + `margin-right` |
| `p` | `padding` | `my` | `margin-top` + `margin-bottom` |
| `pt` | `padding-top` | `display` | `display` |
| `pb` | `padding-bottom` | `pos` | `position` |
| `pl` | `padding-left` | `top` | `top` |
| `pr` | `padding-right` | `bottom` | `bottom` |
| `px` | `padding-left` + `padding-right` | `left` | `left` |
| `py` | `padding-top` + `padding-bottom` | `right` | `right` |

### Usage

```rust
// On HTML elements
div { p: "md", m: "lg", w: "200px", "Padded and margined" }

// On components
Stack { gap: "md", p: "xl", maw: "600px",
    Text { "Constrained content" }
}

// Reactive shorthands
let big = Signal::new(false);
div { p: {|| if big.get() { "xl" } else { "sm" }}, "Dynamic padding" }

// Spacing scale values auto-resolve
div { p: "md" }    // becomes: padding: var(--rinch-spacing-md)
div { p: "20px" }  // becomes: padding: 20px (passed through)
```

### A component prop cannot be named like a shorthand

At a call site every shorthand name is a style, on a component as on an
element: `rsx!` decides from the name alone, because a macro cannot see which
fields the component's struct has. So a `#[component]` prop named `top`,
`left`, `w`, `p`, `display`, `pos` or any other shorthand in the table above,
or `style`, `class`, `ref` or `key` (which `rsx!` also keeps for itself: the
root's style and class, a binding of the root, the `for` key), could never be set:
the value written for it went to the root instead, and the prop kept
its default (issue #3304). Declaring one is a compile error at the prop, which
asks for another name (`ceiling` for a `top`, `width_px` for a `w`):

```rust
#[component]
pub fn Plot(top: Memo<f64>) -> NodeHandle { … }
// error: component prop `top` cannot be set from `rsx!`: at a call site `top:`
//        is the style shorthand for `top` on the component's root element, …
```

A component written by hand (`impl Component`) is not checked, and the same
holds there: `Paper`'s `p` and `Space`'s `w` and `h` fields are set only from
Rust, and `Paper { p: "md" }` in `rsx!` pads the root through the shorthand.

### Application Order

`style:` is **merged, not assigned** (issue #647). Its declarations are laid over whatever is already on the element — a shorthand prop, something the runtime wrote through `set_style()`, and on a component every inline declaration the component's own `render` wrote — last-wins per property:

```rust
// The component publishes `--rinch-modal-z-index: 517` on its root from
// `render`; the caller's `margin: 0` joins it rather than replacing it.
Modal { z_index: 517, style: "margin: 0" }

// `padding` survives the first signal change. It used to be erased, because
// the re-firing `style:` effect wrote the whole `style` attribute.
div { style: {|| format!("color: {}", tint.get())}, p: "md" }
```

Shorthands are applied through `set_style()` after component rendering and after the `style:` prop, so **a shorthand wins a collision with `style:` at mount**:

```rust
div { style: "padding: 0", p: "12px" }   // padding is 12px
```

**A reactive `style:` takes that back on its first re-fire, and keeps it:**

```rust
let css = Signal::new(String::from("padding: 0"));
div { style: {move || css.get()}, p: "12px" }
// padding is 12px at mount, and 0 from the first `css.set(...)` onward
```

The shorthand is applied once, at mount; nothing re-asserts it. Declaring the same property from both props on one element is the mistake — pick one. Everything else composes:

```rust
let css = Signal::new(String::from("margin: 0"));
div { style: {move || css.get()}, mt: "8px" }   // margin-top stays 8px, always
```

That second line is the shape the merge has to get right, and it is not a collision: `margin-top` beats `margin` only while it stays *after* it in the block, so a re-run must overwrite the closure's `margin` where it stands rather than removing and re-appending it. A reactive `style:` also never accumulates — a property the closure has stopped naming is removed, or restored to the value it had been overriding — and it leaves alone any property whose current value somebody else has written since, rather than reverting a value it never saw.

An element with no second author on its style attribute keeps the author's string verbatim, on every fire.

### One parser, and what it does with an awkward value

Every author of an inline style — a `style:` prop, a style shorthand, a `set_style()` from a component or the runtime — splits and re-joins the attribute with the same parser ([issue #670](https://github.com/joeleaver/rinch/issues/670)). Four things follow that you can rely on:

- **A `;` or `:` inside `url(…)`, `"…"` or `'…'` is part of that value.** A `background-image: url(data:image/png;base64,…)` already on the element survives every later write by anybody else. `rinch-dom` used to split on a bare `;`, so the next unrelated `set_style()` on that node cut the URI in half and the image vanished.
- **A property name is ASCII case-insensitive**, as CSS makes it ([issue #711](https://github.com/joeleaver/rinch/issues/711)). `style: "color: blue; COLOR: red"` is one property declared twice, not two properties, and a later `set_style("color", …)` replaces it however either was spelled. A **custom property** is the exception and is compared exactly: `--Foo` and `--foo` are two variables, here and in a browser.
- **A property declared twice collapses at the *last* declaration's position**, which is what a browser does. That is behaviour and not spelling as soon as a shorthand is involved: `style: "inset: 0px; left: 25px; inset: 4px"` computes a `left` of `4px`, because the surviving `inset` sits after the `left` it overrides.
- **…but the value that survives is the `!important` one**, which is not always the last. `style: "color: red !important; color: blue"` stays red, as in a browser. The slot still moves to the last declaration's position; only the value is decided by priority.

One caveat on the last two, and it only bites on invalid CSS ([issue #722](https://github.com/joeleaver/rinch/issues/722)): rinch collapses duplicates **before** validity where a browser collapses after. A browser throws an invalid declaration away as it parses, so the duplicate never competes; rinch keeps it, and the property can end up with no usable value. `style: "color: notacolor !important; color: blue"` computes blue in a browser and falls back to black here. Two valid declarations — the only shape worth writing — behave identically.

What the attribute reads back as afterwards is the **CSSOM-touched** form: names lowercased, duplicates collapsed. A browser keeps the author's bytes in `getAttribute("style")` until something touches the CSSOM and rinch re-serialises on every merge, so rinch reaches that form one write earlier — the two agree on the result, not on when it appears. An element nobody has written to since is untouched either way.

`/* … */` comments are removed before any of this — from a property name as readily as a value — everywhere CSS sees one, and each leaves a space behind, because a comment ends the token before it even though it is not one itself. The two places CSS does not see a comment are inside a string and inside an unquoted `url(…)`, which is a single token: `url(http://a/*b*/c.png)` keeps its `/*b*/` and names the image the author wrote, as in a browser. There is one place a browser sees a comment and keeps it where rinch removes it — the interior of a **custom property** value, where Chrome reads `--x: 1px /* c */ 2px` back verbatim and rinch reads it back as `1px  2px`. The token stream is the same either way, so a `var()` substitution cannot tell; only the attribute string differs. An `!important` is carried through the value untouched; it is read, never rewritten, and the reading honours CSS's own looseness — `red!important`, `red ! IMPORTANT` and `red !ImPoRtAnT` are all important, while a `!important` inside a string or `url(…)`, or one whose `!` is escaped, is ordinary text.

## Styling

Inline styles and CSS classes work like regular HTML:

```rust
rsx! {
    html {
        head {
            style {
                "
                .container { padding: 20px; }
                .highlight { color: red; }
                "
            }
        }
        body {
            div { class: "container",
                span { class: "highlight", "Styled text" }
            }
        }
    }
}
```
