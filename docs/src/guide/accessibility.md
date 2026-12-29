# Accessibility

With the `a11y` feature, each rinch window exposes an accessibility tree to
screen readers and other assistive technologies. The tree is built from the
window's DOM, so the HTML and ARIA you already write give it its meaning.

```toml
rinch = { workspace = true, features = ["desktop", "components", "theme", "a11y"] }
```

On Linux the tree is published over AT-SPI (Orca and other AT-SPI clients).
Windows and macOS have no adapter yet: the feature builds there and does
nothing. In the browser (`rinch-web`), the browser builds the tree from the
real DOM, so the feature isn't needed.

It works beside the tray, the file dialogs and D-Bus clients of your own.

If the build stops with *Both "async-io" (default) and "tokio" features cannot
be enabled at the same time*, another crate in your app uses the same version of
`accesskit_unix` (0.22) with its `async-io` feature; rinch uses `tokio`. What
helps depends on who asks for `async-io`:

- **Your own `Cargo.toml`**, by a default feature: `accesskit_winit` has it among
  its defaults. Give that dependency `default-features = false` and name the
  features you need, with `tokio` in place of `async-io`.
- **A library that names the feature itself.** Slint 1.17 and 1.18 do, and so
  does Bevy 0.20 when its `accesskit_unix` feature is on. No setting of yours
  changes that, so only one of the two can have accessibility in one build: leave
  `accessibility` out of Slint's features (it is a default one), or
  `accesskit_unix` out of Bevy's (it is not), or build rinch without `a11y`.

If the desktop's accessibility service itself restarts while your app runs,
turn the screen reader off and on, or restart the app, to reach its windows
again. An app started on a system without that service needs a restart once the
service is installed.

## What it costs

Nothing until an assistive technology asks for the tree. When one does, the
window builds the whole tree once and then sends only what changes each frame.
When it leaves, the window goes back to costing nothing.

## What a screen reader hears

- **Roles** come from the tag (`button`, `a href`, `input type=checkbox`,
  `h1`–`h6`, `ul`/`li`, `nav`, `main`, `dialog`, tables, ...) or from an
  explicit `role` attribute. If `role` lists several tokens, the first one rinch
  knows is used. Plain `div`s and `span`s add nothing. `role="none"` (or
  `"presentation"`) is ignored, as in Chrome, on an element that takes focus
  (a `tabindex`, or a button, field or link that is not disabled) and on one
  with a global ARIA attribute such as `aria-label` or `aria-describedby`:
  the element keeps the role of its tag.
- **Landmarks** are as in Chrome: a `header` or `footer` is the page's banner
  or content info unless it sits inside an element whose role is `article`,
  `complementary`, `main` or `navigation` (`article`, `aside`, `main` and
  `nav` have them), or inside a `section` with no `role` of its own. A
  `role` decides, not the tag: `<nav role="button">` takes nothing, and nor
  does a `region`. A `region` (a `<section>`, or `role="region"`) is one only
  when it has a name: an `aria-label` that is not blank, a `title`, or an
  `aria-labelledby` naming an element that exists. Without one it is a plain
  container.
- **Names** are looked for in this order: `aria-labelledby`, `aria-label`, a
  `<label>` (by `for` or by wrapping), `alt`, a button's text, `title`, then
  `placeholder`. Write `aria-label` on an icon-only button.
- **Descriptions** come from `aria-describedby`.
- **States** come from `checked`, `aria-checked`, `aria-pressed`,
  `aria-expanded`, `aria-selected` and `selected`, `disabled`, `readonly`,
  `required` and `aria-invalid`. As in Chrome, a `<fieldset disabled>`
  disables the controls inside it (not those in its first `<legend>`) and not
  itself, a disabled `<select>` or `<optgroup>` its options, and
  `aria-disabled="true"` the element and every focusable element inside it
  (an inner `aria-disabled="false"` ends that).
- **Values** are a text field's text (a password field says only its length),
  a `<select>`'s choice, and a range's `value`/`min`/`max`/`step`
  (`aria-valuenow` and the rest on custom controls).
- **Hidden content** is left out: `display: none`, `visibility: hidden`, the
  `hidden` attribute and `aria-hidden="true"`.
- **Focus** follows the keyboard: the focused field, control or editor.
- **Actions:** a screen reader can focus a control, click it, step a slider
  or spin button (rinch presses the arrow keys, so your `onkeydown` handles
  it), set a text field's value (your `oninput` fires, as for typing) and
  scroll something into view. A disabled control offers none of these but
  the scroll.
  Everything inside an element with an `onclick` can be clicked, which runs
  that handler, as Chrome offers it; `aria-disabled` and a disabled fieldset
  do not stop that (a mouse click there reaches the handler too), but a
  disabled control does: a click on the text inside a disabled button does
  nothing. An element inside the button with an `onclick` of its own can
  still be clicked.

## Announcements

To have a screen reader announce something, write it into a live region:

```rust
let status = Signal::new(String::new());
rsx! {
    div { role: "status", {|| status.get()} }
}
// Later: status.set("Moved CPU card to position 3".into());
```

`role: "status"` (and `<output>`) is polite: it waits until the user stops
being read to. `role: "alert"` or `aria-live: "assertive"` interrupts. Keep
the region in the page from the start and change its text; a region that is
added already holding text may not be announced. The whole region is read
out each time.

rinch's components set these for you. Button, TextInput, Checkbox, Switch
(heard as a switch), Select (a combobox showing its choice) and Tabs (the
selected tab) are all covered. The rich-text editor shows its paragraphs and
text, and a screen reader can move its caret and selection.

How it works: `docs/internals/accessibility.md`.
