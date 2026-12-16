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

## What it costs

Nothing until an assistive technology asks for the tree. When one does, the
window builds the whole tree once and then sends only what changes each frame.
When it leaves, the window goes back to costing nothing.

## What a screen reader hears

- **Roles** come from the tag (`button`, `a href`, `input type=checkbox`,
  `h1`–`h6`, `ul`/`li`, `nav`, `main`, `dialog`, tables, ...) or from an
  explicit `role` attribute. If `role` lists several tokens, the first one rinch
  knows is used. Plain `div`s and `span`s add nothing.
- **Names** are looked for in this order: `aria-labelledby`, `aria-label`, a
  `<label>` (by `for` or by wrapping), `alt`, a button's text, `title`, then
  `placeholder`. Write `aria-label` on an icon-only button.
- **Descriptions** come from `aria-describedby`.
- **States** come from `checked`, `aria-checked`, `aria-pressed`,
  `aria-expanded`, `aria-selected` and `selected`, `disabled`, `readonly`,
  `required` and `aria-invalid`.
- **Values** are a text field's text (a password field says only its length),
  a `<select>`'s choice, and a range's `value`/`min`/`max`/`step`
  (`aria-valuenow` and the rest on custom controls).
- **Hidden content** is left out: `display: none`, `visibility: hidden`, the
  `hidden` attribute and `aria-hidden="true"`.
- **Focus** follows the keyboard: the focused field, control or editor.

rinch's components set these for you. Button, TextInput, Checkbox, Switch
(heard as a switch), Select (a combobox showing its choice) and Tabs (the
selected tab) are all covered. The rich-text editor shows its paragraphs and
text, and a screen reader can move its caret and selection.

How it works: `docs/internals/accessibility.md`.
