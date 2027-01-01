# Component Props Reference

This page lists every prop for every component in `rinch-components`. All components use `#[derive(Default)]` unless noted, meaning `Option<T>` defaults to `None` and `bool` defaults to `false`.

**Keeping this page honest:** this file is hand-maintained (prose, worked examples, and "Custom Default" callouts don't survive mechanical regeneration), so it *will* drift from the component structs again. Before trusting or editing a prop table, run `python3 scripts/audit_component_props_doc.py` from the repo root — it cross-references every row here against the real `pub struct` fields in `crates/rinch-components/src/*.rs` and prints every type mismatch, missing row, and stray row it finds (see the script's own docstring for the handful of known non-issues it also reports, e.g. `Callback` vs a fully-qualified `rinch_core::Callback` spelling that source uses in a few files — same type, not a bug).

**String props:** All text/string component props are now `String` type (not `Option<String>`). Empty string `""` means "not set/use default". The RSX macro auto-converts string literals: `variant: "filled"` becomes `String::from("filled")`.

**Float literals:** Float literals are auto-wrapped: `value: 30.0` becomes `Some(30.0)` for `Option<f32>` fields.

**Universal props:** All components support `style:` and `class:` in RSX, which are applied to the component's root DOM element. These support reactive closures `{|| expr}`. So does any **hyphenated attribute** — `data-nofocus: ""`, `aria-label: "…"` — and any **quoted** name — `"title": "…"`, `"id": "…"`, `"role": "…"` (#1653) — which are written on the root the way they would be on an HTML element; a bare `title:` is the component's own field (a heading on `Alert`, `Modal`, …). See [Attributes on a component](rsx-syntax.md#attributes-on-a-component).

Both **merge** with what the component itself put on that root rather than replacing it: `class:` is added to the component's own classes, and `style:` is laid over the component's own inline declarations, last-wins per property. That matters because a component's inline style is not decoration — it is how a component publishes a prop to its own stylesheet, and every overlay's `z_index` is a custom property written there. `style:` used to write the whole attribute, which erased all of them ([issue #647](https://github.com/joeleaver/rinch/issues/647)).

A reactive `style:` takes its *own* previous declarations back on each re-run, so it never accumulates: a property the closure has stopped naming is removed, or restored to the value it had been overriding. It overwrites a property it still names where that property stands rather than re-appending it, and it leaves alone one whose current value somebody else has since written. The one case it does not settle is a same-property collision with a style shorthand — see [Application Order](./rsx-syntax.md#application-order).

A reactive `class:` has the same memory: it takes off the words it last wrote before adding the new ones, so it never accumulates its own old values. It does not reach a class it has **never named** — but naming one is enough to own it. A word the closure emits is the closure's to remove, so a re-run that stops naming it takes it off and nothing puts it back, and that holds for a class the component itself wrote, its **base class** included: `class: {|| if p.get() { "rinch-checkbox marker" } else { "marker" }}` strips `rinch-checkbox` off the element permanently. That is [issue #647](https://github.com/joeleaver/rinch/issues/647)'s mechanism and the rule the reactive `style:` follows too — don't name a class the component owns.

**The merge only holds if the component keeps its side of it.** A `class:` prop is applied to the handle `Component::render` *returned*, which is after the component has built its tree and registered its effects. A component effect that then rewrote the whole `class` attribute — from a base string captured during `render` — therefore discarded the caller's class on its first run, and there was no way to get it back short of a re-render. `Checkbox { class: "compact", checked_fn: … }` styled correctly until the user clicked it once ([issue #717](https://github.com/joeleaver/rinch/issues/717)). So **a component effect adds and removes the one class it is responsible for** (`NodeHandle::add_class` / `remove_class`) and never writes `class` wholesale. `add_class` is idempotent, as `DOMTokenList.add` is, so an effect that re-runs without changing its answer leaves the attribute alone.

**Style shorthands:** All elements and components support CSS shorthand props like `w`, `h`, `m`, `p`, `maw`, etc. These expand to `set_style()` calls and compose with component styles. Spacing scale values (`xs`, `sm`, `md`, `lg`, `xl`) auto-resolve to `var(--rinch-spacing-{value})`:

```rust
// Shorthands work on both HTML elements and components
div { p: "md", m: "lg", w: "200px", "Styled div" }
Stack { gap: "md", p: "xl", maw: "600px",
    Text { "Content" }
}
```

See [Style Shorthands](./rsx-syntax.md#style-shorthands) for the full list.

Because every shorthand name is a style at a call site, a `#[component]` of your own cannot declare a prop with one of those names, or `style`, `class`, `ref` or `key`: it is a compile error asking for another name (issue #3304). See [A component prop cannot be named like a shorthand](./rsx-syntax.md#a-component-prop-cannot-be-named-like-a-shorthand).

**Prop auto-wrapping:** The `rsx!` macro automatically wraps prop values. See [RSX Prop Transformation Rules](./rsx-syntax.md#prop-transformation-rules) — do NOT manually wrap in `Some(...)`.

**All props are reactive:** Every component prop accepts a reactive closure `{|| expr}` in addition to a static value. When any prop uses a closure, the component automatically re-renders when the signals inside change:

```rust
let active = Signal::new(false);

// Static prop value
Button { variant: "filled", "Always filled" }

// Reactive prop value — re-renders when `active` changes
Button { variant: {|| if active.get() { "filled" } else { "outline" }}, "Toggle" }
```

For more efficient surgical updates (no full re-render), use `_fn` suffix props where available (e.g., `value_fn`, `checked_fn`, `opened_fn`).

A `value_fn` write to the text field that currently holds focus is adopted by the field (issue #238): the next keystroke edits the written text, the caret and selection keep their logical position through the rewrite, the write is deferred during an IME composition, and it never commits `onchange` by itself. See [Controlled Input Pattern](components.md#controlled-input-pattern).

---

## Layout

### Stack

Vertical flex container.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `gap` | `String` | `""` | Spacing between children (xs, sm, md, lg, xl or CSS value) |
| `align` | `String` | `""` | CSS `align-items` (e.g., "center", "flex-start") |
| `justify` | `String` | `""` | CSS `justify-content` |

### Group

Horizontal flex container.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `gap` | `String` | `""` | Spacing between children (xs, sm, md, lg, xl or CSS value) |
| `align` | `String` | `""` | CSS `align-items` |
| `justify` | `String` | `""` | CSS `justify-content` |
| `wrap` | `bool` | `false` | Enable flex-wrap |
| `grow` | `bool` | `false` | Children flex-grow: 1 |

### SimpleGrid

Auto-layout grid.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `cols` | `Option<u32>` | `None` | Number of columns (default 1) |
| `min_child_width` | `String` | `""` | Min column width for auto-fill; overrides `cols` |
| `spacing` | `String` | `""` | Gap between items (xs, sm, md, lg, xl or CSS value) |
| `vertical_spacing` | `String` | `""` | Vertical gap (xs, sm, md, lg, xl or CSS value); falls back to `spacing` |

The props write only custom properties on the grid's inline style
(`--rinch-simple-grid-cols`, `--rinch-simple-grid-template` for
`min_child_width`, `--rinch-simple-grid-gap`, `--rinch-simple-grid-row-gap`),
each only when set. The grid itself (`display: grid`, the template, the gaps) is
the `.rinch-simple-grid` rule, which reads them with the defaults above as
fallbacks. So an app stylesheet can change the layout, for example per
breakpoint: `@media (max-width: 600px) { .my-grid.rinch-simple-grid {
grid-template-columns: 1fr; } }` (the second class outranks the component's
rule), or set the variables on the grid when the prop is unset. The variables
stop at the grid's children, so a nested SimpleGrid keeps its own defaults.
There is no `breakpoints` prop.

### Container

Centered max-width wrapper.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `size` | `String` | `""` | Max-width (xs, sm, md, lg, xl) |
| `fluid` | `bool` | `false` | Full width (no max-width) |

### Center

Centers content horizontally and vertically.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `inline` | `bool` | `false` | Use inline-flex instead of flex |

### Space

Empty spacing element.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `w` | `String` | `""` | Width (spacing scale or CSS value) |
| `h` | `String` | `""` | Height (spacing scale or CSS value) |

---

## Buttons

### Button

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `variant` | `String` | `""` | "filled", "outline", "light", "subtle", "transparent", "white", "default", "gradient". `light` (and the hover fill of `outline`/`subtle`) paints the scheme-aware `--rinch-<color>-light` tokens (see theming.md, Variant Colors) |
| `size` | `String` | `""` | xs, sm, md, lg, xl |
| `color` | `String` | `""` | A theme color name, or a raw CSS colour (`#…`, `rgb(…)`, `hsl(…)`; its hover and light shades are mixed from it, #2197) |
| `disabled` | `bool` | `false` | |
| `loading` | `bool` | `false` | The label stays in place but hidden (`.rinch-button__label`, so the width holds) and the shared `Loader` is drawn over it in the button's text colour (`.rinch-button__loader`); the button stops taking clicks. Until #2197 it only added a class and showed no spinner |
| `loader_type` | `String` | `""` | The loader drawn while `loading`: "oval", "bars", "dots". Empty uses the app's `LoaderDefaults`, then oval |
| `loader` | `Option<SectionRenderer>` | `None` | A custom loader drawn while `loading` (`loader: Some(renderer)`) |
| `type` | `String` | `""` | The HTML `type`: "submit", "button", "reset". Empty writes none, which HTML (and Chrome) read as `submit`; say `"button"` for a button inside a form that must not submit it |
| `full_width` | `bool` | `false` | |
| `radius` | `String` | `""` | Border radius override |
| `onclick` | `Option<Callback>` | `None` | Click handler |

### ActionIcon

Icon-only button. For text-based action buttons, use `Button` with compact styling.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `icon` | `Option<TablerIcon>` | `None` | Tabler icon to display |
| `variant` | `String` | `""` | Same variants as Button |
| `size` | `String` | `""` | xs, sm, md, lg, xl |
| `color` | `String` | `""` | Theme color name or raw CSS colour |
| `radius` | `String` | `""` | |
| `disabled` | `bool` | `false` | |
| `loading` | `bool` | `false` | Draws the shared `Loader` (in `.rinch-action-icon__loader`, 60% of the button, in its text colour) in place of the icon |
| `loader_type` | `String` | `""` | The loader drawn while `loading`: "oval", "bars", "dots". Empty uses the app's `LoaderDefaults`, then oval |
| `loader` | `Option<SectionRenderer>` | `None` | A custom loader drawn while `loading` |
| `icon_size` | `Option<u32>` | `None` | The icon's edge length in px. Unset, it follows `size`: 12 / 14 / 18 / 22 / 28 for xs…xl |
| `icon_style` | `TablerIconStyle` | `Outline` | The icon's style, `Outline` or `Filled` |
| `aria_label` | `String` | `""` | The `aria-label` on the root `<button>`: an accessible name without the tooltip `title` shows. Empty writes none |
| `type` | `String` | `""` | The HTML `type`. Empty is `"button"` — unlike `Button`, an icon button inside a form is almost never its submit button, so this keeps rinch's earlier fixed value as the default; say `"submit"` to make it one |
| `title` | `String` | `""` | The `title` attribute on the root `<button>`: its tooltip (on desktop too, #1646) and the accessible name an icon-only button otherwise lacks. Empty writes none. A reactive value re-renders the button; `"title": {|| …}` rewrites only the attribute (#1653) |
| `onclick` | `Option<Callback>` | `None` | Click handler |

### CloseButton

Draws a stroked X, sized by `icon_size` or by `size`. Until issue #474 it drew
nothing at all: the glyph was an empty `<span class="rinch-icon rinch-icon--close">`
and no stylesheet in the workspace matches that class.

The glyph carries `rinch-icon rinch-icon--close`, and its size is published on it
as `--rinch-close-button-icon-size`, which the one-class rule `.rinch-icon--close`
spends. Until #2199 the size was an inline `width`/`height`, which no stylesheet
could override; now an app rule such as `.rinch-close-button svg { width: 20px;
height: 20px; }` resizes it. Children, when given, replace the glyph.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `size` | `String` | `""` | xs, sm, md, lg, xl |
| `radius` | `String` | `""` | |
| `disabled` | `bool` | `false` | |
| `icon_size` | `Option<u32>` | `None` | The X's edge length in px. Unset, it follows `size`: 12 / 14 / 16 / 20 / 24 for xs…xl |
| `icon` | `Option<TablerIcon>` | `None` | A Tabler icon drawn instead of the X, at the same size |
| `aria_label` | `String` | `""` | The button's `aria-label`. Empty is `"Close"` |
| `type` | `String` | `""` | The HTML `type`. Empty is `"button"`, so a close button inside a form never submits it |
| `title` | `String` | `""` | The `title` attribute on the root `<button>` (its tooltip); empty writes none. The accessible name stays `aria_label` (by default "Close"). A reactive value re-renders the button; `"title": {|| …}` rewrites only the attribute (#1653) |
| `onclick` | `Option<Callback>` | `None` | Click handler |

---

## Form Inputs

The rich-text `Editor`'s props (`editor`, `content`, `read_only`, `spellcheck`) are listed in the [ContentEditable guide](./contenteditable.md).

### TextInput

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `id` | `String` | `""` | The field's `id` (Mantine's `id`); empty generates a unique `rinch-field-{n}`. The label's `for` names it — so a press on the label focuses the field — and the description/error are `{id}-description`/`{id}-error`, named by the field's `aria-describedby` (#2034). A quoted `"id"` root attribute goes on the wrapper instead |
| `placeholder` | `String` | `""` | |
| `description` | `String` | `""` | Help text below input |
| `error` | `String` | `""` | Error message; shows error styling |
| `size` | `String` | `""` | xs, sm, md, lg, xl |
| `disabled` | `bool` | `false` | |
| `autofocus` | `bool` | `false` | The field's `autofocus` attribute (#2168): an opening `Popover`, `Modal` or `Drawer` moves the keyboard to it, and so does the page's first mount, as a browser does for `autofocus` |
| `required` | `bool` | `false` | |
| `radius` | `String` | `""` | One of `xs sm md lg xl`, rounding the field. Empty keeps the theme's default radius |
| `input_type` | `String` | `""` | HTML input type ("text", "email", etc.) |
| `value` | `String` | `""` | Static value |
| `value_fn` | `Option<ReactiveString>` | `None` | Reactive value binding (auto-wrapped) |
| `oninput` | `Option<InputCallback>` | `None` | Receives `String` |
| `onchange` | `Option<InputCallback>` | `None` | Commit boundary (#226): fires once with the final value when the gesture ends (blur after a modification, or Enter); only if the value changed since focus |
| `onsubmit` | `Option<Callback>` | `None` | Fires on Enter key |
| `spellcheck` | `Option<bool>` | `None` | Spellchecking for the field (#2862): `false` turns it off, `true` turns it on inside a subtree that turned it off, `None` inherits the nearest ancestor's `spellcheck` (on by default). See [Spellcheck](./spellcheck.md) |
| `autocomplete` | `String` | `""` | The field's HTML `autocomplete` attribute (#3028), e.g. `username`, `email`, `current-password`, `new-password`, `one-time-code`, which password managers and the browser's autofill read. Empty writes no attribute (the browser's default). Accepts `{|| expr}`. On desktop it is kept on the element; there is no autofill there |
| `inputmode` | `String` | `""` | The field's HTML `inputmode` attribute (#3048): which on-screen keyboard a touch device shows, one of `none`, `text`, `decimal`, `numeric`, `tel`, `search`, `email`, `url` (`numeric` gives a one-time-code field a digit pad). Empty writes no attribute (the browser's default). Accepts `{|| expr}`. iOS shows that keyboard too (`none` is its default one there); on desktop it is kept on the element and changes nothing |

### Textarea

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `id` | `String` | `""` | The field's `id` (Mantine's `id`); empty generates a unique `rinch-field-{n}`. The label's `for` names it — so a press on the label focuses the field — and the description/error are `{id}-description`/`{id}-error`, named by the field's `aria-describedby` (#2034). A quoted `"id"` root attribute goes on the wrapper instead |
| `description` | `String` | `""` | |
| `error` | `String` | `""` | |
| `placeholder` | `String` | `""` | |
| `size` | `String` | `""` | |
| `disabled` | `bool` | `false` | |
| `required` | `bool` | `false` | |
| `autosize` | `bool` | `false` | Sizes the control by its text with `field-sizing: content` (#3203): as tall as its lines as laid out, wrapped lines included, between `min_rows` lines (it replaces the size step's floor) and `max_rows` (past which it scrolls). Follows every value and width change. The floor and the cap are lines inside the field's own padding and border, under either `box-sizing`, and the app's own `min-height`/`max-height` still apply on top: the larger floor and the smaller cap win (#3264). In a browser without `field-sizing` (Firefox, Safari) `rows` is also kept at the value's `\n`-line count, so it grows by explicit lines only there |
| `min_rows` | `Option<u32>` | `None` | Visible rows; sizes the control to that many lines. Defaults to 2 (HTML default) when unset. A larger CSS `min-height` wins. With `autosize`, the floor it never shrinks below (at most `max_rows`), in lines of its own text |
| `max_rows` | `Option<u32>` | `None` | Caps the control at that many lines of its own text, inside its own padding and border (#715, #3264). Written as a line bound (`data-rinch-max-lines`, `rinch_core::dom::line_bounds`): rinch clamps the content height to it, rinch-web writes the matching `max-height` (the smaller of the app's own and the cap). A `min-height` still wins over it, the sheet's 60–120px size-step floor included when it is taller — ordinary CSS `min` over `max`, not a bug; with `autosize` that floor is gone, so every cap binds |
| `value` | `String` | `""` | |
| `value_fn` | `Option<ReactiveString>` | `None` | Reactive value binding (auto-wrapped) |
| `oninput` | `Option<InputCallback>` | `None` | Receives `String` |
| `onchange` | `Option<InputCallback>` | `None` | Commit boundary (#226): fires once with the final value when the gesture ends (blur after a modification); only if the value changed since focus |
| `spellcheck` | `Option<bool>` | `None` | Spellchecking for the field (#2862): `false` turns it off, `true` turns it on inside a subtree that turned it off, `None` inherits the nearest ancestor's `spellcheck` (on by default). See [Spellcheck](./spellcheck.md) |
| `autocomplete` | `String` | `""` | The field's HTML `autocomplete` attribute (#3028), e.g. `username`, `email`, `current-password`, `new-password`, `one-time-code`, which password managers and the browser's autofill read. Empty writes no attribute (the browser's default). Accepts `{|| expr}`. On desktop it is kept on the element; there is no autofill there |
| `inputmode` | `String` | `""` | The field's HTML `inputmode` attribute (#3048): which on-screen keyboard a touch device shows, one of `none`, `text`, `decimal`, `numeric`, `tel`, `search`, `email`, `url` (`numeric` gives a one-time-code field a digit pad). Empty writes no attribute (the browser's default). Accepts `{|| expr}`. iOS shows that keyboard too (`none` is its default one there); on desktop it is kept on the element and changes nothing |

### PasswordInput

Custom Default: `toggle_visibility` defaults to `true`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `id` | `String` | `""` | The field's `id` (Mantine's `id`); empty generates a unique `rinch-field-{n}`. The label's `for` names it — so a press on the label focuses the field — and the description/error are `{id}-description`/`{id}-error`, named by the field's `aria-describedby` (#2034). A quoted `"id"` root attribute goes on the wrapper instead |
| `description` | `String` | `""` | |
| `error` | `String` | `""` | |
| `placeholder` | `String` | `""` | |
| `value` | `String` | `""` | |
| `value_fn` | `Option<ReactiveString>` | `None` | Reactive value binding (auto-wrapped) |
| `visible` | `bool` | `false` | Password visibility state |
| `visible_fn` | `Option<ReactiveBool>` | `None` | Reactive visibility (auto-wrapped) |
| `disabled` | `bool` | `false` | |
| `required` | `bool` | `false` | |
| `autofocus` | `bool` | `false` | |
| `size` | `String` | `""` | |
| `radius` | `String` | `""` | One of `xs sm md lg xl`, rounding the field. The visibility toggle inside keeps its own radius |
| `toggle_visibility` | `bool` | **`true`** | Show/hide the eye toggle button |
| `ontoggle` | `Option<Callback>` | `None` | Fires when visibility toggled |
| `oninput` | `Option<InputCallback>` | `None` | Receives `String` |
| `onchange` | `Option<InputCallback>` | `None` | Commit boundary (#226): fires once with the final value when the gesture ends (blur after a modification, or Enter); only if the value changed since focus |
| `onsubmit` | `Option<Callback>` | `None` | Fires on Enter key, as `TextInput`'s (#3048): the `onchange` commit runs first, then this |
| `autocomplete` | `String` | `""` | The field's HTML `autocomplete` attribute (#3028), e.g. `username`, `email`, `current-password`, `new-password`, `one-time-code`, which password managers and the browser's autofill read. Empty writes no attribute (the browser's default), so a password manager may fill the field; before #3028 it was always `off`. Accepts `{|| expr}`. On desktop it is kept on the element; there is no autofill there |
| `inputmode` | `String` | `""` | The field's HTML `inputmode` attribute (#3048): which on-screen keyboard a touch device shows, one of `none`, `text`, `decimal`, `numeric`, `tel`, `search`, `email`, `url` (`numeric` gives a one-time-code field a digit pad). Empty writes no attribute (the browser's default). Accepts `{|| expr}`. iOS shows that keyboard too (`none` is its default one there); on desktop it is kept on the element and changes nothing |

### NumberInput

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `id` | `String` | `""` | The field's `id` (Mantine's `id`); empty generates a unique `rinch-field-{n}`. The label's `for` names it — so a press on the label focuses the field — and the description/error are `{id}-description`/`{id}-error`, named by the field's `aria-describedby` (#2034). A quoted `"id"` root attribute goes on the wrapper instead |
| `description` | `String` | `""` | |
| `error` | `String` | `""` | |
| `placeholder` | `String` | `""` | |
| `value` | `Option<f64>` | `None` | Initial value; uncontrolled, the steppers move the field from here |
| `value_fn` | `Option<ReactiveString>` | `None` | Reactive value binding (auto-wrapped); when set, it is the field's single write path and the steppers are callback-only |
| `default_value` | `Option<f64>` | `None` | Initial value of an uncontrolled field when `value` is absent |
| `min` | `Option<f64>` | `None` | |
| `max` | `Option<f64>` | `None` | |
| `step` | `Option<f64>` | `None` | |
| `decimal_scale` | `Option<u32>` | `None` | Number of decimal places |
| `prefix` | `String` | `""` | e.g., "$" |
| `suffix` | `String` | `""` | e.g., "kg" |
| `disabled` | `bool` | `false` | |
| `hide_controls` | `bool` | `false` | Hide +/- buttons |
| `required` | `bool` | `false` | |
| `size` | `String` | `""` | |
| `radius` | `String` | `""` | One of `xs sm md lg xl`. Rounds the field, a prefix/suffix and the steppers together |
| `onincrement` | `Option<Callback>` | `None` | Notification; uncontrolled, the component steps the field itself and reports through `oninput` (#501) |
| `ondecrement` | `Option<Callback>` | `None` | Notification (see `onincrement`) |
| `oninput` | `Option<InputCallback>` | `None` | Receives `String` from direct text entry, and — uncontrolled — each stepper-written value |
| `onchange` | `Option<InputCallback>` | `None` | Commit boundary (#226): fires once with the final value when the gesture ends (blur after a modification, or Enter); only if the value changed since focus |
| `autocomplete` | `String` | `""` | The field's HTML `autocomplete` attribute (#3028), e.g. `username`, `email`, `current-password`, `new-password`, `one-time-code`, which password managers and the browser's autofill read. Empty writes no attribute (the browser's default). Accepts `{|| expr}`. On desktop it is kept on the element; there is no autofill there |
| `inputmode` | `String` | `""` | The field's HTML `inputmode` attribute (#3048): which on-screen keyboard a touch device shows, one of `none`, `text`, `decimal`, `numeric`, `tel`, `search`, `email`, `url` (`numeric` gives a one-time-code field a digit pad). Empty writes no attribute (the browser's default). Accepts `{|| expr}`. iOS shows that keyboard too (`none` is its default one there); on desktop it is kept on the element and changes nothing |

### Checkbox

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `description` | `String` | `""` | Secondary line under the label (#707). Puts both in a `.rinch-checkbox__body` column and aligns the box to the first line |
| `size` | `String` | `""` | |
| `disabled` | `bool` | `false` | |
| `checked` | `bool` | `false` | Static checked state |
| `checked_fn` | `Option<ReactiveBool>` | `None` | Reactive checked binding (auto-wrapped) |
| `indeterminate` | `bool` | `false` | |
| `onchange` | `Option<Callback>` | `None` | |

### Switch

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `description` | `String` | `""` | Secondary line under the label (#707). Puts both in a `.rinch-switch__body` column and aligns the track to the first line |
| `size` | `String` | `""` | |
| `disabled` | `bool` | `false` | |
| `checked` | `bool` | `false` | |
| `checked_fn` | `Option<ReactiveBool>` | `None` | Reactive checked binding (auto-wrapped) |
| `label_position` | `String` | `""` | `"start"` puts the label before the track; anything else leaves it after |
| `onchange` | `Option<Callback>` | `None` | |

### Select

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `id` | `String` | `""` | The trigger's `id`; empty generates a unique `rinch-field-{n}`. The trigger is a `div`, which a `for` cannot reach, so it names its label (`{id}-label`) in `aria-labelledby` and a press on the label focuses it; description/error as for `TextInput` (#2034) |
| `description` | `String` | `""` | |
| `error` | `String` | `""` | |
| `placeholder` | `String` | `""` | Shown when nothing is selected: `value` is `""` and no option has the value `""` |
| `size` | `String` | `""` | |
| `disabled` | `bool` | `false` | |
| `required` | `bool` | `false` | |
| `value` | `String` | `""` | `""` selects an option whose value is `""` (a "None" choice shows its label, as a native `<select>` does, #3132); with no such option it means nothing is selected |
| `value_fn` | `Option<ReactiveString>` | `None` | Reactive value binding (auto-wrapped) |
| `onchange` | `Option<InputCallback>` | `None` | Receives selected value as `String` |
| `data` | `Vec<SelectOption>` | `[]` | The list of selectable options |

**Keyboard (#251, #434).** The trigger is focusable; Enter or Space opens the
list, and while it is open ArrowUp/ArrowDown move the highlight (wrapping),
Home/End jump, Enter commits (Space too, unless it is part of a type-ahead
prefix), Escape closes without committing, Tab closes, and typing jumps to the
first matching label. The trigger keeps the focus throughout, a pointer pick
included; focus moving anywhere else closes the list.

Options are passed via `data`, not as children — the trigger's `_children` param
is unused. Build a `Vec<SelectOption>` with `SelectOption::new(value, label)` (a
`SelectOption` is `{ value: String, label: String }`; an empty `label` falls back
to displaying `value`):

```rust
Select {
    data: vec![
        SelectOption::new("us", "United States"),
        SelectOption::new("ca", "Canada"),
    ],
    value_fn: move || country.get(),
    onchange: move |v: String| country.set(v),
}
```

The trigger is a Tab stop (`tabindex="0"`, `role="combobox"`,
`aria-haspopup="listbox"`, and an `aria-expanded` that tracks the open state).
Enter and Space on it toggle the dropdown; the open list's keys are above.

### Radio / RadioGroup

**Radio:**

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `name` | `String` | `""` | Radio group name |
| `value` | `String` | `""` | Radio value |
| `label` | `String` | `""` | |
| `description` | `String` | `""` | |
| `checked` | `bool` | `false` | |
| `checked_fn` | `Option<ReactiveBool>` | `None` | Reactive checked binding (auto-wrapped) |
| `disabled` | `bool` | `false` | |
| `size` | `String` | `""` | |
| `color` | `String` | `""` | |
| `error` | `bool` | `false` | |
| `onchange` | `Option<Callback>` | `None` | |

**RadioGroup:**

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `description` | `String` | `""` | |
| `error` | `String` | `""` | |
| `size` | `String` | `""` | Default size for this group's radios (#707); a `Radio`'s own `size` wins, and a radio records its ask as `data-size` so an explicit `"md"` is not mistaken for an unset one. A radio that arrives later, or moves in from another group, is sized as it lands (#716) |
| `orientation` | `String` | `""` | "horizontal" or "vertical" |

### Slider

A range input modelled on Mantine's Slider and the WAI-ARIA slider pattern. The
slider is one Tab stop (`role="slider"` with `aria-valuenow`, `aria-valuemin`,
`aria-valuemax`, and `aria-valuetext` when a `label` or `label_fn` formats the
value). Keys: Right / Up one `step` up, Left / Down one step down, Page Up / Page
Down by `large_step`, Home / End to the ends; a bound key is consumed even at the
end of the range, and Ctrl / Alt / Meta chords are left to the app. Children
are drawn inside the thumb (Mantine's `thumbChildren`).

Under `direction: rtl` (a `dir="rtl"` on the slider or an ancestor, or the CSS
property) the slider runs from `max` on the left to `min` on the right, as
Chrome's range input does: the thumb, the bar and the marks are drawn from the
right, a press reads the track from the right, and Left steps up and Right
steps down (Up and Down are unchanged). The root has the class
`rinch-slider--rtl` while it is drawn right to left. A change of direction is
drawn as soon as the backend restyles, with no input needed.

A controlled slider with no `onchange` still takes presses, drags and keys (and
fires `onchange_end`), as Mantine's does, but shows the signal unchanged. For a
read-only slider, set `disabled`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `min` | `Option<f64>` | `0` | |
| `max` | `Option<f64>` | `100` | |
| `value` | `Option<f64>` | `0` clamped to the range | Starting value of an uncontrolled slider (Mantine's `defaultValue`); ignored with `value_signal` |
| `value_signal` | `Option<Signal<f64>>` | `None` | Controlled value: the slider shows it and `onchange` writes it. Without it the slider keeps its own value and moves with no callbacks |
| `step` | `Option<f64>` | `1` | Values snap to `min + n * step`, rounded to the step's decimals (`0.1` steps give `0.3`, not `0.30000000000000004`). `0.0` is continuous |
| `large_step` | `Option<f64>` | range / 10, at least `step` | Page Up / Page Down |
| `size` | `String` | `"md"` | xs, sm, md, lg, xl |
| `color` | `String` | `""` | Theme color name or CSS color |
| `radius` | `String` | `""` | |
| `disabled` | `bool` | `false` | No pointer, no keys, no Tab stop, `aria-disabled="true"` |
| `label` | `String` | `""` | Label text with `{value}` replaced (`"{value}%"`); empty shows the value |
| `label_fn` | `Option<Rc<dyn Fn(f64) -> String>>` | `None` | Formats the label from the value; wins over `label`. Write the argument type: `label_fn: move \|v: f64\| format!("{v:.1} dB")` |
| `show_label_on_hover` | `bool` | `true` | Show the label on hover, while dragging and with keyboard focus. Off together with `label_always_on`, there is no label |
| `label_always_on` | `bool` | `false` | Always show the label |
| `marks` | `Vec<SliderMark>` | `[]` | `SliderMark::new(value, label)`: a dot on the track (filled at or below the value) and an optional label under it |
| `inverted` | `bool` | `false` | Fill the bar from the thumb to the end |
| `thumb_label` | `String` | `""` | Accessible name (`aria-label`) |
| `onchange` | `Option<ValueCallback<f64>>` | `None` | Each time the value changes: the press, each drag frame that lands on a new step (not every frame), each key step |
| `onchange_end` | `Option<ValueCallback<f64>>` | `None` | Once when a drag ends (including a drag the runtime ends without a release: a healed missed release, a pointer cancel), and after each key step that moved the value. Put persistence and undo entries here |

---

## Color

### ColorSwatch

A colored square with checkerboard transparency indication.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `color` | `String` | `""` | CSS color value |
| `size` | `String` | `"28px"` | Width and height |
| `radius` | `String` | `"sm"` | Border radius (xs, sm, md, lg, xl or CSS value) |
| `with_shadow` | `bool` | `false` | Show box shadow |
| `onclick` | `Option<Callback>` | `None` | Click handler |

### ColorPicker

Interactive color picker with saturation panel, hue/alpha sliders, hex input, and swatches.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `format` | `String` | `"hex"` | Output format: hex, hexa, rgb, rgba, hsl, hsla |
| `value` | `String` | `""` | Initial color (any parseable CSS color) |
| `value_fn` | `Option<ReactiveString>` | `None` | Reactive external value binding |
| `onchange` | `Option<InputCallback>` | `None` | Fires formatted color string on change |
| `alpha` | `bool` | `false` | Show alpha slider |
| `swatches` | `Vec<String>` | `[]` | Preset swatch colors |
| `swatches_per_row` | `Option<usize>` | `7` | Swatches per row |
| `size` | `String` | `"md"` | Size: sm, md, lg, xl |
| `with_input` | `bool` | `false` | Show hex text input |

**`onchange` reports author edits only.** A value arriving through `value_fn` — a
peer's edit, a programmatic set — is adopted silently: the picker applies all
four of its internal components (hue, saturation, value, alpha) as one batched
transition and fires nothing, because the caller already has that value. Only a
drag, a typed hex or a swatch click reports — once per act, with the completed
colour, never a partially-applied mixture. This is what lets a consumer bind
`value_fn` to the same store `onchange` writes without the two chasing each
other.

**The picker's state survives its own round trip.** An echoing binding — a store
that `value_fn` reads and `onchange` writes back into — no longer degrades the
picker's hue, saturation, or alpha. Emitted colour strings quantize — to 8-bit
RGB under the hex and rgb formats, to whole degrees and percents under hsl — so
the echo of the picker's own emission routinely parses to a slightly different
hue/saturation than the internal state it was formatted from (and to *no* hue
at grey, or no alpha under an alpha-less format like `hex`); the picker
recognises such an echo as its own state and leaves the internal signals
untouched, so dragging saturation down to grey and back resumes the original
hue, and the alpha slider works under the default `hex` format. A genuinely
foreign value (one that denotes a different colour, alpha included) still
applies — and even then, channels the value cannot carry are kept rather than
fabricated: a grey keeps the current hue (unless it *states* one, as any
`hsl()` value does — `hsl(240, 0%, 50%)`, the sub-percent
`hsl(205, 0.3%, 49%)`, and `hsl(0, 0%, 50%)` alike — a stated hue is adopted;
note that a store which re-spells an RGB grey as `hsl()` writes hue 0, and the
picker adopts it), a black keeps hue and saturation, judged by what the value
renders at 8-bit rather than by exact parse floats. One corner is deliberately
conceded: under an alpha-dropping display format, an inbound value that
restates the picker's current RGB with an explicitly opaque alpha
(`rgba(r, g, b, 1)`) is indistinguishable from a normalizing store's echo of
the emission and does not apply — bind an alpha-carrying format (`hexa`,
`rgba`, `hsla`) when external writes need to drive alpha. More generally, the
echo test judges identity at the resolution of the picker's own emission in
the notation the inbound value is written in — 8-bit channels for a hex, named
or `rgb()` value, whole degrees and whole percents for an `hsl()` value, alpha
at two decimals under `rgb()`/`hsl()` — never finer than that notation's
serializer writes, whatever finer channels the parser accepts. A difference the
emission could not have spelled folds as an echo, in both directions: on an
`hsl`-format wire a stated-hue move of a whole degree applies even at very low
chroma, where it does not move the rendered colour by an 8-bit step, while an
inbound `hsl()` value that shares a spelling with the picker's current colour
folds even where 8-bit could tell them apart (a normalizing store re-spelling
the picker's own hex emission as `hsl()` is indistinguishable from it). A
store that re-spells the emission in another notation may also round a *tie*
its own way — `#797e81`'s hue is exactly 202.5°, which rinch writes as 202 and
an exact converter as 203 — so an inbound value compared against what the
picker emits (not what it holds) is accepted at either rounding of the
emission's exact value, and at nothing farther: `#797e82`'s hue is 206⅔°, so a
peer's `hsl(206, …)` under a `hex` display still applies. The text field's
write-back guard judges at the same resolution, so field, thumbs and store stay
in step.

**Accepted colour notations** (everywhere a colour string is read — `value`,
`value_fn`, typed text, swatches): hex in 3, 4, 6, or 8 digits (`#rgb`,
`#rgba`, `#rrggbb`, `#rrggbbaa`, with or without the `#`), `rgb()`/`rgba()`
and `hsl()`/`hsla()` in both the legacy comma syntax and the modern
space-separated syntax (`rgb(51 51 102 / 0.5)`; alpha as a number or a
percentage), and the CSS named colours (`red`, `rebeccapurple`,
`transparent`). Named colours and function names are case-insensitive, as
in CSS. Out-of-range channels clamp to their CSS ranges; hue wraps (#243).

**The text field is the author's while they type.** The hex field parses on
every keystroke, and a valid *prefix* of the colour being typed (`#336` on the
way to `#3366cc`) is already a parseable colour — it updates the preview and
reports through `onchange` live, but the picker never rewrites the field under
the author's caret while its text denotes the colour the picker already holds.
The field text is normalized to the output format when the colour actually
moves away from it (a drag, a swatch click, an external `value_fn` change) —
and, since issue #226, when the typed gesture *commits* (focus leaves the
field, or Enter): a committed shorthand like `336` normalizes to `#333366`,
and committed text that parses as no colour reverts to the colour the picker
holds, so an attribute-reading consumer never sees a stale shorthand outlive
the gesture that typed it. `ColorInput`'s text field follows the same
contract.

"The field's text" here is the field's **live** text, read through
`NodeHandle::live_value` (issue #238) — on the web the `.value` property the
user types into, never the `value` attribute, which there holds only what was
last written programmatically. It is the same read the `value_fn` binding of
`TextInput`, `PasswordInput`, `Textarea` and `NumberInput` makes before
writing, so the echo of a keystroke is not written back there either.

### ColorInput

Text input with inline color preview and dropdown ColorPicker.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | Input label |
| `id` | `String` | `""` | The field's `id` (Mantine's `id`); empty generates a unique `rinch-field-{n}`. The label's `for` names it — so a press on the label focuses the field — and the description/error are `{id}-description`/`{id}-error`, named by the field's `aria-describedby` (#2034). A quoted `"id"` root attribute goes on the wrapper instead |
| `description` | `String` | `""` | Description text below the input |
| `error` | `String` | `""` | Error message (shows error styling) |
| `placeholder` | `String` | `""` | Placeholder text |
| `size` | `String` | `""` | Field size: `xs`, `sm`, `md`, `lg`, `xl`. Unset or unrecognised means `md`. Scales the field's height, padding and font size, and the preview swatch alongside them |
| `radius` | `String` | `""` | Field border radius: `xs`, `sm`, `md`, `lg`, `xl`. Unset or unrecognised leaves the default `sm` |
| `disabled` | `bool` | `false` | Disable the input |
| `value` | `String` | `""` | Current color value |
| `value_fn` | `Option<ReactiveString>` | `None` | Reactive value binding |
| `onchange` | `Option<InputCallback>` | `None` | Fires the formatted color string for every change made in the dropdown picker — a swatch pick, and each frame of a panel or slider drag — and for a typed edit once, at its commit boundary: blur or Enter (#226). Typing previews live in the swatch and the picker but reports only on commit |
| `format` | `String` | `"hex"` | Output format |
| `alpha` | `bool` | `false` | Show alpha slider in picker |
| `swatches` | `Vec<String>` | `[]` | Preset swatch colors |
| `swatches_per_row` | `Option<usize>` | `7` | Swatches per row |
| `disallow_input` | `bool` | `false` | Disallow typing (picker only) |
| `close_on_click_outside` | `bool` | `true` | Mount a backdrop that takes a click outside the field and dismisses the dropdown (#465). Off mounts none, so the click reaches the page under it; the dropdown still closes if that click moves the focus out of the field (#1572). Escape closes the dropdown either way |
| `z_index` | `Option<i32>` | `None` | Stacking level of the open picker's panel; its click-catching backdrop stays one below and the field one above (defaults 100 / 99 / 101, #801) |
| `spellcheck` | `Option<bool>` | `None` | Spellchecking for the colour text field (#2862), as `TextInput`'s. A code with a digit is never checked (the default skip rules) |
| `autocomplete` | `String` | **`"off"`** | The colour text field's HTML `autocomplete` attribute (#3028). Off by default: the picker opens below the field, where the browser would list remembered entries, and a native `<input type="color">` has no autofill. Empty writes no attribute; any other value is written as given |
| `inputmode` | `String` | `""` | The field's HTML `inputmode` attribute (#3048): which on-screen keyboard a touch device shows, one of `none`, `text`, `decimal`, `numeric`, `tel`, `search`, `email`, `url` (`numeric` gives a one-time-code field a digit pad). Empty writes no attribute (the browser's default). Accepts `{|| expr}`. iOS shows that keyboard too (`none` is its default one there); on desktop it is kept on the element and changes nothing |

`size` and `radius` were declared but unread until #263. **`size` always
resolves to a step, `radius` does not**: an unrecognised `size` falls back to
`md` — matching `TextInput`, whose `size` parses with `unwrap_or_default()` —
and `md` reproduces the geometry the field was hard-coded to before, so nothing
resizes by upgrading. An unrecognised `radius` emits no class at all and leaves
the base `--rinch-radius-sm` standing, which is what `DropdownMenu`, `Modal` and
`Card` do.

**The open picker sits at the library's overlay level** (#801): panel 100,
backdrop 99, field 101 — `DropdownMenu`'s and `Popover`'s numbers. It used to
be 1000 / 999 / 1001, which put the backdrop above every `Modal`, `Drawer`,
`Notification` and `Select` popup, so one of those appearing without a click
while the picker was open lost its first press to the backdrop. A `ColorInput`
opened *inside* a modal still orders, because the three levels are compared in
the modal's stacking context. `z_index` raises all three together.

**The dropdown is dismissed four ways**: clicking the field again, clicking
anywhere outside it, and Escape (#465), and the focus leaving the field —
Tab away, a programmatic focus elsewhere, or the window losing focus (#1572),
as Mantine closes it in the input's `onBlur`. Opening puts the keyboard on the
text field, and a press inside the picker panel or on the preview swatch takes
the click but not the keyboard, so picking a colour does not count as leaving.
`close_on_click_outside` is `true` by default, matching every other popover in
the library; turning it off mounts no backdrop at all, so a click outside
reaches whatever is under it rather than being swallowed — and that click still
closes the dropdown when it moves the focus out of the field (a press on a
`data-nofocus` region leaves it open). Escape is not gated by it. (The prop was
declared and read by nothing before that; #263 *removed* it rather than wire it,
because unlike `size` and `radius` there was no behaviour behind it to connect,
and it came back here with the interaction it names.)

Two details follow from what the trigger is. **The field stays clickable while
the picker is open** — it is a text input, not a button, so a click into it
places a caret rather than being swallowed by the dismissal, and it still
toggles the dropdown shut. And **Escape joins the dismiss stack when the
dropdown opens**, not when the input mounts, so a `ColorInput` inside a `Modal`
answers Escape first while its picker is open and leaves the key to the modal
the moment it is closed.

**The dropdown picker is bound to the input's current colour** (#237). Typed
text previews in it live (a parseable keystroke moves its panel and thumbs,
at the typed notation's own grid — a typed `hsl(205, 3%, 49%)` lands the hue
thumb on 205° whatever the display `format`, and a typed `#228be680` moves
the alpha thumb), an external `value_fn` change moves it, and a slider nudge
derives from the colour the input currently holds — never from the colour it
mounted with. An external arrival is silent all the way through: the picker
applies it without reporting, and the input's `onchange` fires nothing the
caller did not author.

**The field shows the colour in the `format` output spelling.** A `value` or
`value_fn` written in another notation (`red`, `hsl(200, 3%, 49%)`) is
displayed re-spelled (`#ff0000`, `#797e81` under `hex`); the field is
rewritten only when the colour moves away from its text, so the author's
mid-typing text is left alone as before, and an unparseable commit reverts
it to the last committed colour in that same spelling. Under an
alpha-dropping `format` (`hex`, `rgb`, `hsl`) an alpha typed into the field
previews in the picker but is dropped at the commit boundary, and an alpha
arriving through `value_fn` is only half-honoured: the dropdown picker adopts
it (its alpha thumb moves when `alpha` is on) and the swatch renders it
translucent, but the field cannot spell it and every change the input
reports drops it. The corner ColorPicker concedes above applies here too: a
later `value_fn` value restating the colour opaque (`#ff0000`,
`rgba(255, 0, 0, 1)`) is indistinguishable from the input's own echo and does
not apply, so the picker keeps the alpha — and the swatch snaps opaque on the
next reported change while the picker's alpha thumb does not — until a value
carrying a different, non-opaque alpha arrives. Bind `hexa`/`rgba`/`hsla`
when alpha must be externally drivable.

---

## Typography

### Text

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `size` | `String` | `""` | xs, sm, md, lg, xl |
| `weight` | `String` | `""` | CSS font-weight |
| `color` | `String` | `""` | `primary`, `dimmed`, `inherit` or a theme palette name (a class, palette shade 6); a shade as `name.N` (`"blue.3"`); a custom palette name (`"brand"`, falling back to the name itself as a CSS colour, so `"crimson"` works); or any CSS colour (`#hex`, `rgb(…)`, `var(…)`). All but the first group go through `--rinch-text-color` (`.rinch-text--custom-color`) |
| `align` | `String` | `""` | CSS text-align |
| `inline` | `bool` | `false` | Use `<span>` instead of `<p>` |
| `truncate` | `bool` | `false` | One line ending in "…" (`.rinch-text--truncate`, a block) |
| `line_clamp` | `Option<u32>` | `None` | Clamp to this many lines, the last ending in "…" (`.rinch-text--line-clamp`, reading `--rinch-text-line-clamp`) |

### Title

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `order` | `Option<u8>` | `None` | Heading level 1-6 |
| `align` | `String` | `""` | CSS text-align |
| `size` | `String` | `""` | Font size independent of `order` (which keeps the tag, weight and line height): `"1"`–`"6"` or `"h1"`–`"h6"` for a level's size, `"xs"`–`"xl"` for the theme's text sizes, or any CSS font size (`"40px"`). The last two go through `--rinch-title-size` (`.rinch-title--custom-size`) |

### Code

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `block` | `bool` | `false` | Block display (`<pre>`) vs inline (`<code>`) |
| `color` | `String` | `""` | |

### Kbd

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `size` | `String` | `""` | xs, sm, md, lg, xl |

### Anchor

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `href` | `String` | `""` | Empty writes no `href`: a placeholder link, as in a browser (not focusable, nothing to follow). It used to be `#`. With an `onclick` too, the anchor is a button for the keyboard: `tabindex="0"` and `role="button"`, so Tab reaches it and Enter or Space runs `onclick` on both backends |
| `target` | `String` | `""` | e.g., "_blank" (which a browser already treats as `noopener`) |
| `rel` | `String` | `""` | Written as given, e.g. `"noreferrer"`; nothing when empty |
| `onclick` | `Option<Callback>` | `None` | Runs on a click or Enter on the link. The click is then the app's: on the web the browser does not follow `href` (the link is marked `data-claim-links="menu"`, which keeps the browser's own link menu), so in-app routing works the same on desktop and web. A middle click reaches it too (`click_context().button` is `Middle`); `click_link()` gives the `href` |
| `size` | `String` | `""` | |
| `underline` | `bool` | `false` | |

### Blockquote

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `cite` | `String` | `""` | Citation source |
| `cite_node` | `Option<SectionRenderer>` | `None` | A custom citation node, drawn in the `<cite>` in place of `cite`. Pass `Some(renderer)` |
| `icon` | `Option<TablerIcon>` | `None` | |
| `color` | `String` | `""` | |
| `radius` | `String` | `""` | |

The children go in a `<div class="rinch-blockquote__body">` (a `<p>` until
#2207, which could not hold block children).

### Mark

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `color` | `String` | `""` | Highlight background color (a palette name, its shade 2). Unset, it is `--rinch-color-mark`, which follows the scheme |

### Highlight

Custom Default: `ignore_case` defaults to `true`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `text` | `String` | `""` | Full text to display |
| `highlight` | `String` | `""` | A substring to highlight |
| `highlights` | `Vec<String>` | `[]` | More substrings to highlight, with `highlight`. Where two match at one place the longer wins; matches never overlap |
| `color` | `String` | `""` | Highlight color. Unset, it is `--rinch-color-mark`, which follows the scheme |
| `ignore_case` | `bool` | **`true`** | Case-insensitive matching, per character by full Unicode lowercase; the text is marked as written |
| `match_class` | `String` | `""` | Extra class(es) on each `<mark>`, beside `rinch-highlight__match` |

---

## Data Display

### Avatar

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `src` | `String` | `""` | Image URL |
| `alt` | `String` | `""` | |
| `name` | `String` | `""` | For initials fallback: the first letters of its first two words, uppercased |
| `initials` | `String` | `""` | Initials to show instead of the ones `name` gives |
| `placeholder_icon` | `Option<TablerIcon>` | `None` | The placeholder's icon when there are no children and no initials. `None` draws a person (`TablerIcon::User`) |
| `size` | `String` | `""` | |
| `radius` | `String` | `""` | |
| `color` | `String` | `""` | |
| `variant` | `String` | `""` | "filled", "light", "outline" |
| `on_error` | `Option<Callback>` | `None` | Runs when the image fails to load (the browser's `error` event; on the desktop, after the layout that learnt of it) |
| `keep_failed_image` | `bool` | `false` | Keep an image that failed to load (its `alt` text shows, as in a browser) instead of replacing it with the placeholder |

Without an image (or once it failed, unless `keep_failed_image`), the avatar shows a placeholder, as Mantine's does: its **children** if it has any (`Avatar { "?" }`), else the initials, else the icon. With an image that loads, the children are not shown.

**AvatarGroup:** `spacing: String` — overlap spacing.

### Badge

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `variant` | `String` | `""` | "filled", "light", "outline", "dot", "transparent", "white", "default", "gradient" |
| `size` | `String` | `""` | |
| `color` | `String` | `""` | A palette name, `primary`, or a raw CSS colour (`#…`, `rgb(…)`, `hsl(…)`). Empty is the primary colour |
| `radius` | `String` | `""` | One of `xs sm md lg xl`. A badge is a pill by default, so this squares it off |
| `full_width` | `bool` | `false` | |
| `left_section` | `Option<SectionRenderer>` | `None` | Content before the label (a status dot, an icon), in `span.rinch-badge__section[data-position="left"]` |
| `right_section` | `Option<SectionRenderer>` | `None` | Content after the label (a remove "x"), in `span.rinch-badge__section[data-position="right"]` |

A badge with a section wraps its children in `span.rinch-badge__label`; one
without keeps them directly in the badge. Every variant reads
`--rinch-badge-color` (the solid colour), `--rinch-badge-light`,
`--rinch-badge-light-color` and `--rinch-badge-text` (the filled variant's
text: the colour's contrast token `--rinch-color-{name}-contrast`, or white or
black computed from a raw colour, #2208). Every badge sets all four itself,
so an app rule that changes one targets the badge (`.my-badge.rinch-badge`),
not an ancestor (#2201).

### Card

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `shadow` | `String` | `""` | xs, sm, md, lg, xl |
| `padding` | `String` | `""` | |
| `radius` | `String` | `""` | |
| `with_border` | `bool` | `false` | |

**CardSection:** `inherit_padding: bool`, `with_border: bool`.

### Paper

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `shadow` | `String` | `""` | xs, sm, md, lg, xl |
| `p` | `String` | `""` | Padding (spacing scale) |
| `radius` | `String` | `""` | |
| `with_border` | `bool` | `false` | |

### Divider

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `orientation` | `String` | `""` | "horizontal" or "vertical" |
| `size` | `String` | `""` | |
| `label` | `String` | `""` | Text label in the divider |
| `label_node` | `Option<SectionRenderer>` | `None` | A custom label node (an icon, ...) in the `.rinch-divider__label` span, in place of `label`. Pass `Some(renderer)` |
| `label_position` | `String` | `""` | "left", "center", "right" |

### Fieldset

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `legend` | `String` | `""` | |
| `variant` | `String` | `""` | "default", "filled", "unstyled" |
| `size` | `String` | `""` | |
| `disabled` | `bool` | `false` | |

### Image

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `src` | `String` | `""` | Image URL |
| `alt` | `String` | `""` | |
| `width` | `String` | `""` | CSS width |
| `height` | `String` | `""` | CSS height |
| `fit` | `String` | `""` | CSS object-fit |
| `radius` | `String` | `""` | |
| `fallback_src` | `String` | `""` | The picture shown when `src` fails to load, or is empty. Tried once: a fallback that fails too does not retry itself. (It used to be a JavaScript `onerror` string, which did nothing on the desktop) |
| `caption` | `String` | `""` | Caption text below image |
| `on_error` | `Option<Callback>` | `None` | Runs each time a picture fails to load: `src`, then `fallback_src` if that fails as well |
| `fallback` | `Option<SectionRenderer>` | `None` | Content that replaces the `<img>` once no picture can be shown (`src` failed or is empty, and `fallback_src` failed or is empty). Pass `Some(renderer)` |

With no fallback, a failed picture shows its `alt` text, as a browser does. An empty `src` loads nothing and fires no `on_error`.

Any `<img>` can take a load failure itself: `img { src: …, onerror: move || … }` (the `data-onerror` attribute). The browser fires it from its `error` event; the desktop fires it after the layout in which the failure arrived, once per failure.

### RenderSurface

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `surface` | `Option<RenderSurfaceHandle>` | `None` | The surface to show, from `create_render_surface()`. Pass `Some(handle)` |
| `pace` | `bool` | `false` | `true` has the surface [set the pace](./game-engine.md#while-the-interface-is-busy-presenter_thread) of its window from the mount on. `false` leaves the handle's own setting (`set_pace`) alone. No effect without a presenter thread |

### GameViewport

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `name` | `String` | `""` | The viewport's name: the one given to `create_render_surface_with_name()`, or asked of `RinchContext::viewport_rect` |
| `pace` | `bool` | `false` | As `RenderSurface`'s, for the surface of that name, made before the viewport or after |

`RenderSurface` and `GameViewport` have had `pace` since December 2026. In `rsx!` nothing changes; a struct literal in plain Rust has to name it, or end in `..Default::default()`: `RenderSurface { surface: Some(handle), ..Default::default() }`.

### List / ListItem

**List:**

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `type` | `String` | `""` | "ordered" or "unordered" |
| `size` | `String` | `""` | |
| `spacing` | `String` | `""` | |
| `center` | `bool` | `false` | Center items with icons |
| `icon` | `Option<TablerIcon>` | `None` | Default icon for this list's items that set none (#707); a `ListItem`'s own `icon` wins, and an item that arrives later, or moves in from another list, takes it as it lands (#716) |
| `icon_node` | `Option<SectionRenderer>` | `None` | A custom default marker node, in place of `icon` (which it wins over), applied exactly as `icon` is; the renderer runs once per item. Pass `Some(renderer)` |
| `with_padding` | `bool` | `false` | |

**ListItem:** `icon: Option<TablerIcon>` — per-item icon override, which beats
`List::icon`; and `icon_node: Option<SectionRenderer>` — a per-item marker node,
which beats the item's `icon` and both of the list's defaults.

A `List` renders *after* its items, so its default cannot reach them as a prop:
it finds each item that built no icon layout of its own and rebuilds that item
into the same markup `ListItem` uses, moving the content it already held into
the content span.

That patch runs at the list's own render **and again on whatever lands beneath
the list afterwards** — a `for` reconcile, a `show_dom` branch, a hand-rolled
`append_child` (issue #716). The second half rides
`rinch_core::dom::on_child_inserted`, a DOM-level hook the four `NodeHandle`
insertion verbs fire: the container registers against its own root and is told,
synchronously, each time a subtree arrives. Synchronously matters — the default
is in place before the frame that shows the new item is laid out, so nothing
flashes.

The same applies to every container default in the library: `RadioGroup::size`
and the four `Stepper` props, `active` included. An item **moved** from one
container into another re-resolves against the one it now belongs to, because a
container marks the values it supplied as its own (`data-list-icon` on a list
item) and will not touch a value the child asked for itself.

`rinch_core::dom::on_child_removed` is the other half, and a container takes it
only if its per-item answer depends on a sibling's **position** (issue #745).
`Stepper` does — a step that goes moves every step behind it backwards, which
renumbers it and can restate it — so it registers both (and on either event
re-derives only the steps that moved: one it has already settled at the position
it still holds costs three attribute reads, issue #748); `List` and `RadioGroup`
register only the insertion half, since no row going away can change the icon or
the size the next one should have. It is fired by the four verbs that take a
node out of a tree (`remove_child`, `remove`, `discard`, and `replace_with` for
the node it displaces) and by the implicit detach an insertion verb performs when
handed a node that already has a parent, which is what tells the container a
child **moved away**. `set_text` on an element that has children and
`set_inner_html` replace the whole child list, and fire it as well (issue
#1440). A batched `DomUpdate::SetText` (`UpdateBatch::apply`) does not.

Because of that, a step's `state`, `step` and `disabled` are read when the step
arrives or moves, not on every change to the list: change them through the
`StepperStep` props (which re-renders the step), not by writing `data-state`,
`data-step` or `data-step-disabled` on a mounted step by hand or through a reactive root
attribute.

The removal half is handed the node the subtree *left* — its former parent —
rather than the node that went, because a removed node is detached and after a
`discard` may have been retired by the backend. A reorder inside one parent
fires the insertion half only: the child set did not change.

The rule a container applies to a *nested* container is the same one its
render-time walk applies downwards, read upwards: every registered ancestor is
told about an insertion, and each declines a node whose chain up to it crosses
one of its own items. So a `List` inside another list's item owns its own rows.
A removal is tested against the same chain, starting at the parent it left.

`Stepper` is the one that has to hand something *back* down. A step's state
decides which icon it draws, and a step draws its icon before its stepper
exists — so a step with no `state` of its own renders the icons for the states
it might be moved into and leaves them in its icon box, hidden, for the stepper
to promote (issue #709). Promotion re-parents the glyph out of its wrapper
before the wrapper goes, since a `discard` retires the whole subtree (issue
#719).

**A glyph the step's props supplied is parked, not discarded, when the step
stops drawing it** (issue #716). An insertion moves the steps after it, a
removal moves them the other way (issue #745), and a keyed `for` **reorder**
moves a step in either direction, so a step this stepper put into completed can
be displaced back out of it — and its `icon` is a
`TablerIcon` in props that no patch of the rendered tree could rebuild, so it
goes back into a hidden wrapper under the content key it serves. A built-in —
the tick, or the step number — is rebuildable from nothing and still leaves by
`discard`. Every parked alternate is kept for as long as the stepper owns the
step's state; a step that named its own `state` is in that state wherever it
moves, so for it they are all dropped.

The markers on a step's icon box are therefore records of the step's **props**
rather than of what it last drew, which is what lets the pass re-run:
`data-icon-has` names the content keys the box holds a real glyph for,
`data-icon-live` names the key showing, and `data-step-derived` on the step says
this stepper wrote its `data-step` rather than the caller.

---

## Feedback

### Alert

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `color` | `String` | `""` | A palette name, `primary`, `info`/`success`/`warning`/`error`, or a raw CSS colour. Empty is blue |
| `variant` | `String` | `""` | "filled", "light", "outline", "transparent", "white", "default" |
| `title` | `String` | `""` | |
| `title_section` | `Option<SectionRenderer>` | `None` | The title as nodes, inside `.rinch-alert__title`; wins over `title` |
| `role` | `String` | `""` | The root's ARIA role. Empty is `"alert"` (as Mantine's Alert); `"status"` is a polite live region |
| `radius` | `String` | `""` | |
| `with_close_button` | `bool` | `false` | |
| `close_button_label` | `String` | `""` | The close button's `aria-label`. Empty is `"Close"` |
| `icon` | `Option<TablerIcon>` | `None` | |
| `onclose` | `Option<Callback>` | `None` | |

Every variant reads `--rinch-alert-color` (filled background, outline),
`--rinch-alert-light`, `--rinch-alert-light-text`, `--rinch-alert-light-strong`
(the light title), `--rinch-alert-filled-text` (the colour's contrast token,
`--rinch-color-{name}-contrast`; yellow-9 on `yellow`; #2208) and
`--rinch-alert-outline-text`; a built-in colour's class sets all of them, any
other colour sets all of them inline (#2200), so a nested Alert inherits none. `--rinch-alert-close-hover` is the close
button's hover background.

### Loader

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `type` | `String` | `""` | "oval", "bars", "dots". Empty uses the app's `LoaderDefaults`, then oval |
| `size` | `String` | `""` | |
| `color` | `String` | `""` | |
| `aria_label` | `String` | `""` | The loader's `aria-label` (it is `role="status"`). Empty is `"Loading"` |
| `custom` | `Option<SectionRenderer>` | `None` | A custom loader drawn inside the sized `.rinch-loader` box (class `rinch-loader--custom`) in place of the built-in kinds; wins over `type` |

`Loader` is also what a loading `Button`, `ActionIcon` and `StepperStep` draw
(#2205), so an app sets its loader once for all of them with the
`LoaderDefaults` context, near the root:

```rust
create_context(LoaderDefaults { r#type: "dots".into(), ..Default::default() });
// or a custom loader everywhere:
create_context(LoaderDefaults { custom: Some(my_spinner), ..Default::default() });
```

A loader's own `type` or `custom` (and a component's `loader_type`/`loader`)
wins over the context.

### Progress

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `value` | `Option<f32>` | `None` | `0..=max`. `None` with no `value_fn` is an indeterminate bar, as a `<progress>` without a value |
| `value_fn` | `Option<ReactiveF32>` | `None` | Reactive value binding (auto-wrapped); moves the bar and `aria-valuenow` |
| `max` | `Option<f32>` | `None` | A full bar's value. `None`, or a value that is not a positive number, is 100 (Chrome's `<progress>` defaults to 1.0; 100 keeps a `value` a percentage) |
| `indeterminate` | `bool` | `false` | An indeterminate bar (a sweeping segment, no `aria-valuenow`) whatever the value |
| `indeterminate_fn` | `Option<ReactiveBool>` | `None` | Reactive `indeterminate` (auto-wrapped); wins over `indeterminate` |
| `aria_label` | `String` | `""` | The bar's `aria-label`. Empty writes none |
| `color` | `String` | `""` | |
| `size` | `String` | `""` | |
| `radius` | `String` | `""` | |
| `striped` | `bool` | `false` | |
| `animated` | `bool` | `false` | |

A value change animates the width (`width 200ms ease`, as Mantine's Progress
animates it). `--rinch-progress-transition` changes it; `none` makes a change
jump, as Chrome's `<progress>` does. `--rinch-progress-indeterminate-duration` (1.5s) times
the indeterminate sweep, and `--rinch-progress-stripe-color` colours the
stripes.

### Skeleton

Custom Default: `animate` and `visible` default to `true`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `width` | `String` | `""` | |
| `height` | `String` | `""` | |
| `radius` | `String` | `""` | |
| `circle` | `bool` | `false` | |
| `animate` | `bool` | **`true`** | |
| `duration` | `String` | `""` | One sweep of the animation (`"800ms"`); empty is `1.5s`. Written to `--rinch-skeleton-duration` |
| `visible` | `bool` | **`true`** | `false` renders the children instead, in a `<span class="rinch-skeleton__content">` with `display: contents`, so they lay out as the parent's own (a flex or grid parent sees each child) |

---

## Overlays

**`z_index` on an overlay** (issue #474). `Modal`, `Drawer`, `Popover`,
`DropdownMenu`, `Notification` and `ColorInput` (#801) each paint more than one box, and the boxes
have to stay ordered against each other: a modal's panel above its overlay, a
menu's backdrop below its panel. `z_index` therefore names the level of the
component's *base* layer — the one whose stylesheet number the per-component
table below quotes — and every other layer keeps its existing offset from it.
So `Modal { z_index: 500 }` is overlay 500 / panel 501, and
`DropdownMenu { z_index: 500 }` is panel 500 / backdrop 499; one number moves
the component as a piece. Leaving it unset keeps the stylesheet's own levels.

Every layer that carries a level is a *positioned* box — `fixed` for the
`Modal`/`Drawer` roots, the `DropdownMenu` backdrop and the `Notification`;
`absolute` or `relative` for the panels inside them — so the level orders it
within its nearest ancestor stacking context rather than against the whole
page. See the stacking-context notes in CLAUDE.md if a raised overlay still
sits under something.

One limit worth knowing: the level is published as an inherited custom
property, so an overlay of the **same type** nested inside a raised one inherits
its level instead of falling back to the default — Chromium does exactly the
same with the same CSS, and before this prop existed both were equal anyway.

A component-level `style:` prop is safe to combine with it. It used to replace
the root's whole inline style, which dropped the published level and silently
returned the overlay to its stylesheet default (issue #647, fixed); a `style:`
now merges into the root's own declarations the way `class:` and the style
shorthands always have. See the **Universal props** note at the top of this page.

**Dismissing an overlay** (issue #474). `close_on_escape`, and
`Popover::close_on_click_outside`, and `Notification::auto_close` were declared
and read by nothing until the dismissal PR. All three now work, on desktop and
on the web, and all three are requests rather than actions: they invoke
`onclose`, and **it is the app that closes the overlay** by writing the signal
`opened_fn` reads. An overlay with no `onclose` has nowhere to send the request,
so it registers nothing and leaves the key or the click to the app.

*Escape* goes through the **dismiss stack** — a last-in-first-out list every
open overlay joins while it is mounted. The innermost open overlay answers the
key and the ones beneath it do not, so nesting works; an overlay that is mounted
but **closed** passes the key down rather than swallowing it; and a key nothing
takes reaches the app unchanged. Some things beat it, all pre-existing and all
correct: a document-level
[`set_keyboard_interceptor`](./focus.md#the-document-level-interceptor), which
is the app saying it means to have Escape, and an in-progress drag, which
Escape cancels — both on either backend — plus, on `rinch-web` only, a focused
`RenderSurface`, which swallows every key there. An open native `<select>`
popup takes it too, but by joining this same stack rather than by beating it.
A custom overlay of your own joins the same stack with
[`push_dismiss_handler`](./focus.md#the-dismiss-stack) — reach for that rather
than an interceptor, which is one slot per document and so cannot nest. **When**
to join it is a real choice and these three overlays make the opposite one from
`ColorInput`'s dropdown and the `<select>` popup (they register at mount, anchored
at their root, so one written inside another still answers Escape first, #803); see
[Register at mount, or at open](./focus.md#the-dismiss-stack).

*Outside clicks* on a `Popover` are a browser's light dismiss by default
(#2168): a press outside it, of any button, closes it, and the press, its focus
change and its click still reach what is under the pointer; nothing covers the
page, so hover keeps working. That is what `popover="auto"` and Mantine's
`Popover` do. The components that are modal, or that have no browser
equivalent of that, catch the outside click with an invisible full-viewport
backdrop rendered while open, one stacking level under their own panel, so a
click on the overlay's own content still reaches the content; `Modal` and
`Drawer` use their dimming overlay for this, and a `Popover` with
`outside_press_passthrough: false` gets one. Each such backdrop carries `data-backdrop`
(`rinch_core::events::BACKDROP_ATTRIBUTE`), so a press of **any** button outside
dismisses, not only a left one. A custom overlay's own backdrop needs it too, or
a right or middle press outside it is swallowed by the backdrop and does nothing
(#1093): a `data-rid` without it runs for a left press only.

*`auto_close`* arms a timer when the notification **opens** and cancels it if
the notification closes — or unmounts — first, so a toast the user dismisses by
hand does not fire `onclose` a second time at its original deadline, and one
that is shown again gets a fresh delay. `0` is off.

*`trap_focus`* contains **Tab** inside the overlay while it is open: the
component stamps `data-trap-focus` on its root, and both backends cycle Tab and
Shift+Tab within that element instead of walking the page. A *click* outside is
untouched — the pointer is not trapped, as a *non-modal* dialog's is not.

On `Modal` and `Drawer` it also **moves focus into the overlay when it opens
and gives it back when it closes**, because it is the prop that says the
overlay is modal: they focus their first control (or an `autofocus` one).
`Popover` does both without a trap (#2168), as a browser's popover does: by
default it moves focus only for an `autofocus` child (`initial_focus`), the
HTML popover API's rule rather than the dialog's, and gives it back on close
(`return_focus`). Closing restores the element that held the keyboard when the
overlay opened, provided that element can still take focus, and unmounting while
open does the same. A claim the user had already moved outside the overlay is
left alone. Details, the nesting rule and the backend timing are in the
[focus guide](focus.md#containing-tab-inside-an-overlay).

*`lock_scroll`* holds the page still while the overlay is open, and this is the
one overlay behaviour that **works differently on the two backends**. Desktop
refuses the *scroll gesture*: a wheel (which is also what a touch scroll and the
MCP `scroll` tool arrive as) and a scrollbar-thumb press are rejected for any
container that is not inside a locking overlay, so the dialog's own
`overflow: auto` body still scrolls while the page behind does not. Nothing is
restyled, so the page does not move and its scroll position is exactly where the
user left it. The web sets `overflow: hidden` on the real `<html>`, because
rinch cannot gate the browser's own wheel — which **also removes the page's
scrollbar**, so a web page with a classic (non-overlay) scrollbar shifts
sideways when an overlay opens, and a desktop one does not. That is the whole of
the divergence.

Two more things follow from "the gesture, not the style" on desktop, and neither
has a web equivalent:

- The page's scrollbar is still **painted** while it is locked. You can see it;
  it will not move. Nothing is drawn differently, only refused.
- Only *input* is gated. Programmatic scrolling — `NodeHandle::set_scroll_top`,
  an app scrolling a list behind the dialog on purpose — still works. Desktop
  has no keyboard page-scrolling (PageDown and the arrows scroll nothing at the
  document level), so there is nothing to gate there.
- A scrollbar drag already **in flight** when the lock arrives is ended, not
  left to keep scrolling the page while the button is held.
- The native `<select>` popup is **exempt**: its option list is appended to
  `<body>`, so it is not inside any overlay's root, and a long list inside a
  dialog would otherwise be unscrollable. A scroll container of your own that
  sits outside the overlay and must keep scrolling while it is open (a popup
  portalled to `<body>`, a panel that paints over the dialog) says so with
  **`data-scroll-lock-exempt`**; the DOM menu bar's dropdowns carry it. See
  [Focus](./focus.md#a-scroll-container-outside-the-overlay-data-scroll-lock-exempt).

On the web the lock is the whole page even in island mode — there is one
`<html>` — so a rinch `Modal` inside an island freezes its host page too.

Locks are **counted**: two overlays open and the inner one closing leaves the
page locked, and an overlay that unmounts while still open releases its own.
A custom overlay of your own takes one with
`node.set_scroll_locked(true)` on its root — the node matters, it is the subtree
that stays scrollable — and must release it on close *and* on unmount.

### Tooltip

The open state is the class **`rinch-tooltip--opened`** on the root, added and
removed by the hover effect. `.rinch-tooltip__content` is `display: none` and
that class is what reveals it, so styling the open tooltip — or overriding how
it appears — is a rule of your own against `.rinch-tooltip--opened`. Spell it
with a **child** combinator, `.rinch-tooltip--opened > .rinch-tooltip__content`,
as the shipped sheet does: the content is a direct child of the root, and a
descendant rule also reaches any tooltip nested inside this one's target. Before
[issue #760](https://github.com/joeleaver/rinch/issues/760) the class was
emitted and matched by nothing, while the reveal was an inline `style` rewrite
on the content node.

`disabled` wins over `opened`: `Tooltip { opened: true, disabled: true }` shows
nothing. Before #760 it showed the content, because the inline reveal outranked
the sheet's `.rinch-tooltip--disabled` rule.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | Tooltip text |
| `position` | `String` | `""` | "top", "bottom", "left", "right" |
| `color` | `String` | `""` | |
| `opened` | `bool` | `false` | |
| `disabled` | `bool` | `false` | |
| `with_arrow` | `bool` | `false` | |
| `multiline` | `bool` | `false` | |
| `width` | `String` | `""` | |

### Modal

Custom Default: `with_overlay`, `close_on_click_outside`, `close_on_escape`, `with_close_button`, `lock_scroll`, `trap_focus` all default to `true`.

Positioned with `top: var(--rinch-window-top-inset, 0px)`, so it clears any window chrome rinch draws (the Linux in-app menu bar, the `BorderlessWindow` titlebar) and is flush with the top of a plain window. See [Theming](./theming.md#window-chrome-inset).

A modal taller than the window fits inside it (#2508): the panel shrinks to the area below the inset, keeping the `xl` gaps, and its body scrolls, so the title and close button stay in view. Content you put in the body scrolls with it.

**`footer` pins a row below the body** that never scrolls, for the dialog's buttons. It takes the same renderer as `BorderlessWindow`'s `left_section`/`right_section` (`SectionRenderer`, an `Rc<dyn Fn(&mut RenderScope) -> NodeHandle>`, passed as `footer: Some(renderer)`). The panel is a column of header, body and footer; the header and footer keep their height and the body takes the rest and scrolls, so in a very short window the body gives way first, down to its own padding. The footer is `.rinch-modal__footer`: a flex row ending its children (`justify-content: flex-end`) with a `gap` of `--rinch-spacing-sm`, padded like the body (the `padding` prop applies to both), with a 1px top border. The border is always drawn, not only while the body is scrolled away from its bottom: that would need the body's overflow at open, after a resize and after a content change, and rinch has no post-layout signal for it. Restyle any of it on the class, e.g. `.rinch-modal__footer { border-top: none; }`. The footer is inside the modal, so `trap_focus` includes its buttons, and Tab runs header (close button), body, footer. Without a footer (the default) no footer element is rendered.

```rust
let footer: SectionRenderer = Rc::new(move |__scope| rsx! {
    Fragment {
        Button { variant: "default", onclick: move || open.set(false), "Cancel" }
        Button { onclick: move || { save(); open.set(false) }, "Save" }
    }
});

rsx! {
    Modal { opened_fn: move || open.get(), onclose: move || open.set(false),
        title: "Edit profile", footer: Some(footer),
        TextInput { label: "Name" }
    }
}
```

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `opened` | `bool` | `false` | |
| `opened_fn` | `Option<ReactiveBool>` | `None` | Reactive open state (auto-wrapped) |
| `title` | `String` | `""` | |
| `size` | `String` | `""` | |
| `radius` | `String` | `""` | |
| `with_overlay` | `bool` | **`true`** | |
| `overlay_opacity` | `Option<f32>` | `None` | Backdrop alpha, 0-1 (default 0.75). Applies to the dimming overlay, not the panel |
| `overlay_blur` | `String` | `""` | |
| `centered` | `bool` | `false` | |
| `close_on_click_outside` | `bool` | **`true`** | A click on the dimming overlay invokes `onclose` |
| `close_on_escape` | `bool` | **`true`** | Escape invokes `onclose` while this is the innermost open overlay |
| `with_close_button` | `bool` | **`true`** | |
| `padding` | `String` | `""` | |
| `z_index` | `Option<i32>` | `None` | Stacking level of the whole modal: the full-viewport overlay sits here and the panel one above it (defaults 200 / 201) |
| `lock_scroll` | `bool` | **`true`** | Holds the page still while open. Desktop refuses the gesture, web sets `overflow: hidden` on `<html>` — see [Overlays](#overlays) |
| `trap_focus` | `bool` | **`true`** | Tab cycles inside the overlay while it is open (#474) |
| `onclose` | `Option<Callback>` | `None` | |
| `footer` | `Option<SectionRenderer>` | `None` | A pinned row below the scrolling body (`.rinch-modal__footer`), for the dialog's buttons. Pass `Some(renderer)` |

### Drawer

Custom Default: `with_overlay`, `close_on_click_outside`, `close_on_escape`, `with_close_button`, `lock_scroll`, `trap_focus` all default to `true`.

Positioned with `top: var(--rinch-window-top-inset, 0px)`, so it clears any window chrome rinch draws (the Linux in-app menu bar, the `BorderlessWindow` titlebar) and is flush with the top of a plain window. See [Theming](./theming.md#window-chrome-inset).

**Opening slides the panel in over 300ms, and closing slides it back out.** The closed drawer is `visibility: hidden`, not `display: none` (issue #751), which is what lets the slide run: an element that was not being rendered has no before-change style, so a `display` flip and a `transform` retarget in one style pass animate nothing — on either backend, since a browser refuses the same shape. See [The before-change style, and who has one](../architecture/rendering-pipeline.md). Hidden this way the drawer is still excluded from paint — its title and body text included, which desktop drew until issue #829 — from hit testing and from the Tab order. The slide-out keeps the root visible for the 300ms with `transition: visibility 0s linear 300ms` on the closed state (issues #413, #759), so for those 300ms the closing drawer paints, takes clicks and is reachable by Tab, as it is in a browser; its focus trap is released at the close itself. Reopening part way through cancels the pending hide. An app that wants the old instant close can declare `.rinch-drawer__root--hidden { transition: none !important; }`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `opened` | `bool` | `false` | |
| `opened_fn` | `Option<ReactiveBool>` | `None` | Reactive open state (auto-wrapped) |
| `title` | `String` | `""` | |
| `position` | `String` | `""` | "left", "right", "top", "bottom" |
| `size` | `String` | `""` | |
| `with_overlay` | `bool` | **`true`** | |
| `overlay_opacity` | `Option<f32>` | `None` | Backdrop alpha, 0-1 (default 0.75). Applies to the dimming overlay, not the panel |
| `close_on_click_outside` | `bool` | **`true`** | A click on the dimming overlay invokes `onclose` |
| `close_on_escape` | `bool` | **`true`** | Escape invokes `onclose` while this is the innermost open overlay |
| `with_close_button` | `bool` | **`true`** | |
| `padding` | `String` | `""` | |
| `z_index` | `Option<i32>` | `None` | Stacking level of the whole drawer: the overlay sits here and the panel one above it (defaults 200 / 201) |
| `lock_scroll` | `bool` | **`true`** | Holds the page still while open. Desktop refuses the gesture, web sets `overflow: hidden` on `<html>` — see [Overlays](#overlays) |
| `trap_focus` | `bool` | **`true`** | Tab cycles inside the overlay while it is open (#474) |
| `onclose` | `Option<Callback>` | `None` | |

### Notification

Custom Default: `with_close_button` defaults to `true`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `opened` | `bool` | `false` | |
| `opened_fn` | `Option<ReactiveBool>` | `None` | Reactive open state (auto-wrapped) |
| `title` | `String` | `""` | |
| `color` | `String` | `""` | |
| `position` | `String` | `""` | Toast position. The `top-*` variants offset by `--rinch-window-top-inset` so they clear window chrome |
| `radius` | `String` | `""` | |
| `with_close_button` | `bool` | **`true`** | |
| `with_border` | `bool` | `false` | |
| `icon` | `Option<TablerIcon>` | `None` | |
| `auto_close` | `u32` | `0` | Invoke `onclose` this many ms after it opens (0 = disabled). Cancelled if it closes or unmounts first |
| `loading` | `bool` | `false` | |
| `z_index` | `Option<i32>` | `None` | Stacking level of the toast (default 300) |
| `onclose` | `Option<Callback>` | `None` | |

### Popover

Custom Default: `close_on_click_outside`, `outside_press_passthrough`,
`close_on_escape`, `return_focus`, `flip` and `shift` default to `true`.

`Popover` had **no close callback and no reactive open state** until #474, so
neither dismissal prop had anywhere to send a request. Both `onclose` and
`opened_fn` were added then, matching `DropdownMenu`; a `Popover` without
`onclose` still renders, and simply cannot dismiss itself.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `opened` | `bool` | `false` | |
| `opened_fn` | `Option<ReactiveBool>` | `None` | Reactive open state (auto-wrapped) |
| `position` | `String` | `""` | The side and alignment of the dropdown: `top`, `bottom` (the default), `left`, `right`, each with `-start` or `-end` |
| `offset` | `Option<i32>` | `None` | The gap between target and dropdown, in px (8) |
| `radius` | `String` | `""` | |
| `shadow` | `String` | `""` | |
| `with_arrow` | `bool` | `false` | |
| `arrow_size` | `Option<f32>` | `None` | |
| `arrow_offset` | `Option<f32>` | `None` | |
| `close_on_click_outside` | `bool` | **`true`** | A press outside the popover (its target and its dropdown), of any button, invokes `onclose` |
| `outside_press_passthrough` | `bool` | **`true`** | That press still reaches what it landed on, as a browser's light dismiss does (#2168). `false` renders an invisible backdrop while open that takes it: the first click outside only closes the popover |
| `close_on_escape` | `bool` | **`true`** | Escape invokes `onclose` while this is the innermost open overlay |
| `width` | `String` | `""` | |
| `z_index` | `Option<i32>` | `None` | Stacking level of the dropdown; the backdrop of `outside_press_passthrough: false` stays one below (defaults 100 / 99) |
| `trap_focus` | `bool` | `false` | Tab cycles inside the popover (target + dropdown) while it is open (#474); the focus then always goes back on close |
| `initial_focus` | `String` | `""` | Where the keyboard goes on open (#2168): `"auto"` (or empty) to the dropdown's first `autofocus` element, and nowhere without one, as a browser's popover; `"first"` as a dialog, the `autofocus` element else the first focusable one; `"none"` leaves it where it is |
| `return_focus` | `bool` | **`true`** | On close, the keyboard goes back to what had it when the popover opened, only while the focus is inside the popover or nowhere (#2168) |
| `flip` | `bool` | **`true`** | Open on the opposite side when the dropdown does not fit on its own and fits there. `false` keeps `position`'s side, capping a top or bottom dropdown to the room there (it scrolls) |
| `shift` | `bool` | **`true`** | Move the dropdown back inside the window along the target's edge when it runs past the window's edge. `false` keeps it aligned as `position` says |
| `collision_padding` | `Option<f32>` | `None` | The space a shift or a cap keeps from the window's edge, in px (8) |
| `auto_size` | `bool` | `false` | Cap the dropdown to the room it has on every side, as Mantine's `middlewares.size` does: a `left`/`right` one in width to the room beside the target, and any one on the cross axis to the window less `collision_padding`; it scrolls (#3662) |
| `on_position_change` | `Option<ValueCallback<String>>` | `None` | Invoked with the position used (`"top-start"`, `"bottom"`, …) when a flip changes it, on an open or while open; never for the position the popover opens at (#3662) |
| `onclose` | `Option<Callback>` | `None` | Invoked when the popover asks to close |

Sub-components: **PopoverTarget** (no props), **PopoverDropdown** (no props).

**Light dismiss** (#2168). With the defaults, a press outside an open popover
closes it and goes on: on another button it clicks that button, on a field it
focuses the field, on another popover's trigger it opens that popover. "Outside"
is the DOM's outside: the target is inside (so a toggling trigger toggles once),
and so is anything written inside the dropdown, a `Select`'s list, a menu, a
nested popover and their own backdrops included. A press on a `Select`'s
backdrop inside the dropdown closes the list, not the popover. A press outside
two unrelated open popovers closes both. Desktop and web judge the press the
same way, before it is delivered. An app that opens the popover from a control
outside `PopoverTarget` should move that control into it: from outside, the
opening control's press is an outside press that closes the popover before its
click toggles it open again.

**Focus** (#2168). The keyboard moves on open and goes back on close without
`trap_focus`, as a browser's `popover` does, so a settings popover can put the
caret in its first field with `TextInput { autofocus: true, … }`. A close made
by a press elsewhere gives the focus back first, then the press moves it, so
the field the user clicked keeps it. `initial_focus` and `return_focus` turn
each half off.

**Placement.** The dropdown is placed on each open and follows its target
while open; `flip` and `shift` are Floating UI's middlewares of those names,
both on as in Mantine's `Popover` and Chrome's own popups. CSS anchor
positioning flips only when asked to, which is `flip: false`.

While open it is placed again as Floating UI's `autoUpdate` does (#3662): when
the target moves (a scroll, a card that moved), when the window changes size
(so a dropdown that flipped up for want of room flips back once there is room
again, a page scrollbar appearing or going included), and it is measured again
when the target changes size or the dropdown's content changes height or wants
more width (#3675). A closed popover watches none of this and costs nothing.
Content that gets narrower narrows the dropdown with it (#3690), and it widens
back, up to the width it opened at, when its content widens again or a
shrink-to-fit width (`width: "auto"`) has more room where it now is (#3743).

### ContextMenu

A context menu that behaves as Chrome's native one does (#2170). Its open state
is its own unless `opened_fn` gives it the app's.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `opened_fn` | `Option<ReactiveBool>` | `None` | Controlled mode: the app's own state says whether it is open. An open request then only calls `on_open` (which sets that state), and a close calls `on_close` |
| `on_open` | `Option<ContextMenuOpenHook>` | `None` | Called with the point `(x, y)` before the menu opens, from a right press, the menu key or the handle; returning `false` cancels the open, as `preventDefault()` does. `rsx!` takes a `move \|x: f32, y: f32\| -> bool` closure |
| `on_close` | `Option<Callback>` | `None` | Called on every close: Escape, an item, a press outside, the handle |
| `disabled` | `bool` | `false` | The target gets no handler: its `contextmenu` goes on to an outer menu, or the text menu in a field. The handle opens nothing either |
| `handle` | `Option<ContextMenuHandle>` | `None` | Open from code: `handle.open_at(x, y)` (viewport px; `false` when refused), `close()`, `is_open()`. A menu whose only child is its `ContextMenuDropdown` has no target and opens only this way, so one menu can serve many rows |
| `open_on_menu_key` | `bool` | **`true`** | The menu key and Shift+F10 open it when the target, or something inside it, holds the focus; the first item is focused, as Chrome selects it. A right-press-opened menu focuses nothing. `false` still takes the key's `contextmenu`, so nothing else (an outer menu, a field's text menu) opens either |
| `reopen_on_context_click` | `bool` | **`true`** | A right press elsewhere while open closes the menu and delivers the press again to what is under it: the same target re-opens at the new point, another target opens its own menu. In a browser too (#3488): the press focuses what is there, fires its `onmousedown`, and a spot with no handler gets the browser's own menu. A macOS Control-click, a pen's barrel button and a right press made while another button is held count as right presses (#3509). `false`: the press only closes. A left press outside always only closes, and reaches nothing |
| `z_index` | `Option<i32>` | `None` | The menu's stacking level; `None` uses `--rinch-context-menu-z-index` (default **400**, above `Modal` 200 and `Notification` 300) |
| `collision_padding` | `Option<f32>` | `None` (4px) | The distance kept from the window edges; `None` uses `--rinch-context-menu-collision-padding` (default 4px) |
| `min_width` | `Option<f32>` | `None` (180px) | The panel's minimum width; `None` uses `--rinch-context-menu-min-width` (default 180px) |
| `close_on_escape` | `bool` | **`true`** | Escape closes the menu and returns the focus to the element that held it when the menu opened. An open `DropdownMenuSub` takes Escape first and closes only itself |
| `keyboard_nav` | `bool` | **`true`** | ArrowUp/ArrowDown/Home/End and type-ahead while open (see [Menus › Keyboard](menus.md#keyboard-in-rendered-menus)) |
| `loop_focus` | `bool` | **`true`** | The arrows wrap at the ends (Chrome's menus: `arrow_key_selection_wraps`) |
| `typeahead` | `bool` | **`true`** | A letter or digit moves to the next item whose label starts with it; a single match is activated (Chrome's `SelectByChar`) |
| `on_key` | `Option<MenuKeyHook>` | `None` | Escape hatch: `Rc<dyn Fn(&KeyEventData) -> bool>` offered every key the open menu would see, first; `true` consumes it. In `rsx!`: `on_key: move \|k: &KeyEventData\| k.key == "x"` |

The dropdown opens at the pointer and is placed by its **measured** size: it
starts at the pointer when it fits to the right and ends there when it fits only
to the left, and hangs from the pointer when it fits below and stands on it when
it fits only above. A menu that fits on neither side opens toward the larger
room and is shifted back by its overflow, `collision_padding` from the edge; a
menu taller than the viewport scrolls. The placement is CSS (a viewport-sized
flex frame with spacers around the dropdown) written from the measured size, so
it is the same on the desktop and in a browser. The stacking level, minimum
width and padding are stylesheet variables, settable from any ancestor or
`:root` as well as through the props.

Sub-components: **ContextMenuTarget** (no props), **ContextMenuDropdown** (no props).

Use `DropdownMenuItem`, `DropdownMenuDivider` and `DropdownMenuSub` as children of `ContextMenuDropdown`.

### DropdownMenu

Custom Default: `close_on_click_outside` and `close_on_item_click` default to `true`.

The open state is the class **`rinch-dropdown-menu--opened`** on the root, kept
in step with `opened_fn` by an effect. One class reveals both boxes —
`.rinch-dropdown-menu__dropdown` and the outside-click
`.rinch-dropdown-menu__backdrop` are `display: none` until it lands. Before
[issue #760](https://github.com/joeleaver/rinch/issues/760) the class matched
nothing and each box was revealed by an inline `style` rewrite. One consequence
of the move: "the dropdown" is now named by its class rather than by its
position among the children, so a child other than a `DropdownMenuDropdown`
passed after the target is *not* hidden with the menu. Use the documented pair.

The `DropdownMenuDropdown` does **not** have to be a direct child of the menu.
`rsx!` often wraps it on its own — a `{Option<NodeHandle>}` child, an `else if`
branch, a component with a reactive prop inside an `if`, a helper component
whose body is an `if` — and a `div` of your own around it is fine too; the menu
opens through any of them. Nesting is handled as well: a closed `DropdownMenu`
inside an open one's panel stays closed (its panel and its backdrop, which would
otherwise take the clicks meant for the outer menu's items), and an open one
inside an open one's panel — a submenu — shows. The panel's open rule is a
descendant rule that excludes any panel with a *closed* menu root between it and
an open ancestor:

```css
.rinch-dropdown-menu--opened .rinch-dropdown-menu__dropdown:not(
  .rinch-dropdown-menu--opened .rinch-dropdown-menu:not(.rinch-dropdown-menu--opened)
  .rinch-dropdown-menu__dropdown)
```

Two consequences of that spelling:

- **A nesting limit:** an open menu C inside the *target* (trigger) of a closed
  menu B that is itself inside an open menu A keeps its panel hidden — B is
  closed and sits between A and C's panel, though C's own root is open. "Inside
  A" means either half of A, its panel **or** its target, and the same holds
  however many closed menus are stacked in triggers between them. (An open menu
  in a closed menu's *panel* is hidden anyway, correctly.) This is a menu in the
  trigger of a menu in a menu; it opened before #760, and the limit is pinned by
  a test so it cannot change silently.
- **Do not put a `display` on a `DropdownMenuDropdown`.** The panel is hidden by
  a single-class rule, (0,1,0), and shown by the open rule, (0,6,0). A `display`
  of your own that beats the hidden rule — a two-class rule such as
  `.my-menu .rinch-dropdown-menu__dropdown { display: flex }`, or an inline
  `style: "display: flex"` — keeps the panel **visible while the menu is
  closed**, so the menu never hides (measured for the two-class rule on desktop
  and in Chrome, and for the inline `style:` on desktop). While
  the menu is open the same declaration loses to the open rule unless it is more
  specific still. Put the layout (`display: flex`, a `gap`) on a child of the
  `DropdownMenuDropdown` instead, as with `TabsPanel`. A `style:` on the panel
  that sets anything *other* than `display` is kept.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `opened` | `bool` | `false` | |
| `opened_fn` | `Option<ReactiveBool>` | `None` | Reactive opened getter — use this for fine-grained updates |
| `on_close` | `Option<Callback>` | `None` | Fired when the user clicks outside the menu or clicks a menu item (with `close_on_click_outside`/`close_on_item_click`); the caller should set their `opened_fn` source to `false` from here |
| `position` | `String` | `""` | |
| `offset` | `Option<i32>` | `None` | |
| `radius` | `String` | `""` | |
| `shadow` | `String` | `""` | |
| `close_on_click_outside` | `bool` | **`true`** | |
| `close_on_item_click` | `bool` | **`true`** | |
| `width` | `String` | `""` | |
| `z_index` | `Option<i32>` | `None` | Stacking level of the menu panel; its click-catching backdrop stays one below (defaults 100 / 99) |
| `close_on_escape` | `bool` | **`true`** | Escape closes the menu (through `on_close`, so it needs one) and returns the focus to the element that held it when the menu opened. An open `DropdownMenuSub` takes Escape first and closes only itself |
| `close_on_focus_leave` | `bool` | **`true`** | The menu closes (through `on_close`) when the focus leaves its target and panel — Tab past the last item, a focus move elsewhere — or the window loses the keyboard, as a WAI-ARIA menu button's menu and Chrome's menus do. `false` keeps it open |
| `keyboard_nav` | `bool` | **`true`** | ArrowUp/ArrowDown/Home/End and type-ahead while open (see [Menus › Keyboard](menus.md#keyboard-in-rendered-menus)) |
| `loop_focus` | `bool` | **`true`** | The arrows wrap at the ends (Chrome's menus: `arrow_key_selection_wraps`) |
| `typeahead` | `bool` | **`true`** | A letter or digit moves to the next item whose label starts with it; a single match is activated (Chrome's `SelectByChar`) |
| `on_key` | `Option<MenuKeyHook>` | `None` | Escape hatch: `Rc<dyn Fn(&KeyEventData) -> bool>` offered every key the open menu would see, first; `true` consumes it. In `rsx!`: `on_key: move \|k: &KeyEventData\| k.key == "x"` |

**DropdownMenuTarget**, **DropdownMenuDropdown**, **DropdownMenuLabel**, **DropdownMenuDivider**: No props.

**DropdownMenuItem:**

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `left_section` | `Option<TablerIcon>` | `None` | |
| `right_section` | `Option<TablerIcon>` | `None` | |
| `color` | `String` | `""` | |
| `disabled` | `bool` | `false` | |
| `onclick` | `Option<Callback>` | `None` | |

**DropdownMenuSub** (#2214) — a cascading submenu row; its children are the
flyout's items. Works in `DropdownMenuDropdown`, `ContextMenuDropdown` and
another `DropdownMenuSub`, to any depth. Choosing an item anywhere in the tree
closes the whole menu. Defaults are Chrome's own menus' (`ui/views/controls/menu`).

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | The row's text |
| `left_section` | `Option<TablerIcon>` | `None` | As `DropdownMenuItem`'s |
| `color` | `String` | `""` | As `DropdownMenuItem`'s |
| `disabled` | `bool` | `false` | Never opens, by pointer or key |
| `chevron` | `Option<TablerIcon>` | `None` | The trailing icon; `None` is `ChevronRight` |
| `hide_chevron` | `bool` | `false` | No trailing icon |
| `open_delay` | `u32` | **`400`** | Hover time before it opens, ms (`MenuConfig::show_delay`) |
| `close_delay` | `u32` | **`400`** | Time on another row of the same panel before it closes, ms (Chrome switches on the same show timer) |
| `open_on_hover` | `bool` | **`true`** | |
| `open_on_click` | `bool` | **`true`** | A press opens it at once |
| `safe_triangle` | `bool` | `false` | Hold it open (and hold sibling rows back) while the pointer moves inside the triangle toward the flyout. Chrome has none; pair it with a short `close_delay` |
| `flip` | `bool` | **`true`** | Open on the panel's left when there is no room on its right |
| `shift` | `bool` | **`true`** | Move it back inside the window at an edge, 4px in; cap and scroll one taller than the window |
| `offset` | `Option<i32>` | `None` | Gap from the parent panel in px, negative overlaps; writes `--rinch-dropdown-menu-sub-offset` on the submenu (default `-3px`, Chromium's `submenu_horizontal_overlap`) |
| `close_on_resize` | `bool` | **`true`** | A window resize or a display scale change closes it (Chrome closes its menus on either); `false` places it again. A page scrollbar appearing is not a resize |

Styling goes through the cascade, so a class or custom property on the menu, any
ancestor or the submenu reaches its flyout: `--rinch-dropdown-menu-sub-offset`,
`--rinch-dropdown-menu-sub-width`, `--rinch-dropdown-menu-sub-z-index`, and the
classes `.rinch-dropdown-menu__sub` (`--opened` while open, `--left` while flipped),
`.rinch-dropdown-menu__sub-trigger`, `.rinch-dropdown-menu__sub-chevron` and
`.rinch-dropdown-menu__sub-dropdown`. The flyout's own `left`, `top` and
`max-height` (and `width`, only for one wider than the window) are written by its
placement, which runs again when its content changes size. Rows carry
`role="menuitem"` (a submenu row also `aria-haspopup`/`aria-expanded`), panels and
flyouts `role="menu"`.

### HoverCard

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `position` | `String` | `""` | |
| `offset` | `Option<i32>` | `None` | |
| `radius` | `String` | `""` | |
| `shadow` | `String` | `""` | |
| `width` | `String` | `""` | |
| `open_delay` | `Option<u32>` | `None` | |
| `close_delay` | `Option<u32>` | `None` | |
| `with_arrow` | `bool` | `false` | |

Sub-components: **HoverCardTarget** (no props), **HoverCardDropdown** (no props).

### LoadingOverlay

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `visible` | `bool` | `false` | |
| `overlay_opacity` | `Option<f32>` | `None` | |
| `overlay_blur` | `String` | `""` | |
| `loader_type` | `String` | `""` | |
| `loader_size` | `String` | `""` | |
| `loader_color` | `String` | `""` | |
| `radius` | `String` | `""` | |
| `z_index` | `Option<i32>` | `None` | |
| `transition_duration` | `Option<u32>` | `None` | |

---

## Navigation

### Tabs

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `value` | `String` | `""` | Active tab value |
| `default_value` | `String` | `""` | |
| `variant` | `String` | `""` | "default", "outline", "pills" |
| `orientation` | `String` | `""` | "horizontal", "vertical" |
| `position` | `String` | `""` | |
| `grow` | `bool` | `false` | |
| `color` | `String` | `""` | |
| `radius` | `String` | `""` | One of `xs sm md lg xl`, rounding the tab buttons. `outline` tabs keep their bottom corners square; the default underline variant has no visible corners to round at rest, though its hover background does |

**TabsList:** `grow: bool`, `justify: String`.

**Tab:**

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `value` | `String` | `""` | Tab identifier |
| `disabled` | `bool` | `false` | |
| `left_section` | `Option<TablerIcon>` | `None` | |
| `right_section` | `Option<TablerIcon>` | `None` | |
| `onclick` | `Option<Callback>` | `None` | |

**TabsPanel:** `value: String` — matches the Tab value.

**The active tab and the hidden panel are both stylable.** The active tab
carries **`data-active="true"`** *and* the class **`rinch-tabs__tab--active`**
(inactive tabs carry `data-active="false"`), and the inactive panel carries the
HTML **`hidden`** attribute, which `.rinch-tabs__panel[hidden]` turns into
`display: none`. All three are what the shipped sheet styles against, and you
can style against them too, with two things to know:

- **Do not put a `display` on a `TabsPanel`.** `hidden` hides a panel only
  through that one rule — desktop has no UA `[hidden]` rule, and a browser's
  loses to any author `display` — so a `display` of your own on the panel that
  wins against `.rinch-tabs__panel[hidden]` (an inline `style: "display: flex"`
  always does) keeps the inactive panel showing, on desktop and in the browser
  alike. Put the layout on a child of the panel instead.
- **Spell a variant rule from the root with child combinators** —
  `.rinch-tabs--pills > .rinch-tabs__list > .rinch-tabs__tab--active`, as the
  shipped sheet does for the active `pills` and `outline` styling and the
  vertical indicator — if your `Tabs` can nest. A `Tabs` inside another's panel
  is inside that root too, so a descendant rule reaches the nested tabs.

The `default` variant's underline is a real element, `.rinch-tabs__tab-indicator`,
appended to each tab button; it carries `transition: background-color 150ms
ease`, so switching tabs animates it. The tab button's own `transition: color`
starts on a switch as well, and the label text — which lives in a child span —
inherits the animated colour and fades with it, in a browser and on desktop
alike (on desktop since #777; before it the label snapped to its new colour).

None of these hooks was live before [issue
#760](https://github.com/joeleaver/rinch/issues/760): the component set neither
hook and wrote the active colour, the `pills` fill, the `outline` border and the
underline inline, so all four of the sheet's `[data-active]`/`--active` rules
(eight selectors) were unreachable and the underline's declared transition never
ran. One visible consequence of handing the indicator to the sheet: a
**vertical** `default` Tabs draws its indicator as a 2px bar down the tab's
right edge, which is what the sheet always declared, where before #760 it drew
the horizontal underline along the tab's bottom edge.

### Accordion

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `value` | `String` | `""` | Active item value |
| `default_value` | `String` | `""` | |
| `variant` | `String` | `""` | "default", "contained", "filled", "separated" |
| `radius` | `String` | `""` | |
| `multiple` | `bool` | `false` | Allow multiple open items |
| `chevron_position` | `String` | `""` | "left", "right" |
| `disable_chevron_rotation` | `bool` | `false` | Holds the chevron still while an item is open (#707), through `data-disable-chevron-rotation` on the root. The rotation is a class rather than an inline style so this can outrank it |

**AccordionItem:** `value: String`.

**AccordionControl:** `disabled: bool`, `icon: Option<TablerIcon>`, `onclick: Option<Callback>`.

**AccordionPanel:** No props.

### Breadcrumbs

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `separator` | `String` | `""` | Separator text, drawn as given (empty: `/`) |
| `separator_icon` | `Option<TablerIcon>` | `None` | A Tabler icon as the separator, in place of the text |
| `separator_fn` | `Option<SectionRenderer>` | `None` | Escape hatch: renders each separator's content; wins over the two above |
| `separator_margin` | `String` | `""` | Spacing around separator |
| `aria_label` | `String` | `""` | The `<nav>`'s accessible name (empty: `"Breadcrumb"`) |

Each separator is a `<span class="rinch-breadcrumbs__separator" aria-hidden="true">`
appended to every item but the last, re-settled when a crumb arrives or leaves
(#2193; it used to be an `::after` whose content came from five whitelisted
strings, so `›` or `|` drew `/`).

**BreadcrumbsItem:**

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `href` | `String` | `""` | A link (`<a href>`) |
| `onclick` | `Option<Callback>` | `None` | In-app routing. Without `href` the item is a `<button type="button">` drawn as the link |
| `active` | `Option<bool>` | `None` | The current page: styled as the current item, with `aria-current="page"`. `None` means "when it has neither `href` nor `onclick`" |

### Pagination

Custom Default: `total`, `value`, `siblings`, `boundaries` default to `1`; `with_controls` defaults to `true`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `total` | `u32` | **`1`** | Total number of pages |
| `value` | `u32` | **`1`** | Current page |
| `siblings` | `u32` | **`1`** | Pages visible on each side |
| `boundaries` | `u32` | **`1`** | Pages at start/end |
| `size` | `String` | `""` | |
| `radius` | `String` | `""` | |
| `with_edges` | `bool` | `false` | Show first/last page buttons |
| `with_controls` | `bool` | **`true`** | Show prev/next buttons |
| `color` | `String` | `""` | |
| `disabled` | `bool` | `false` | |
| `gap` | `String` | `""` | |
| `onchange` | `Option<ValueCallback<u32>>` | `None` | Receives page number |
| `aria_label` | `String` | `""` | The `<nav>`'s accessible name (empty: `"Pagination"`) |
| `first_label` | `String` | `""` | First-page control's accessible name (empty: `"First page"`) |
| `previous_label` | `String` | `""` | Previous-page control's accessible name (empty: `"Previous page"`) |
| `next_label` | `String` | `""` | Next-page control's accessible name (empty: `"Next page"`) |
| `last_label` | `String` | `""` | Last-page control's accessible name (empty: `"Last page"`) |
| `first_icon` | `Option<TablerIcon>` | `None` | In place of the double chevron |
| `previous_icon` | `Option<TablerIcon>` | `None` | In place of the chevron |
| `next_icon` | `Option<TablerIcon>` | `None` | In place of the chevron |
| `last_icon` | `Option<TablerIcon>` | `None` | In place of the double chevron |
| `dots` | `String` | `""` | Text for a gap in the page list (empty: `"..."`) |
| `render_item` | `Option<PaginationItemRenderer>` | `None` | Escape hatch: `Rc<dyn Fn(&mut RenderScope, u32, bool) -> NodeHandle>`, called with the page and whether it is active; draws the page button's content, the button (classes, `aria-current`, click) stays the component's. Pass it as `Some(Rc::new(...))` |

The active page carries `aria-current="page"` (#2194). Its text colour is
`--rinch-pagination-active-text`; unset, it is the text colour for the
active fill (`--rinch-pagination-contrast` from `color`, else
`--rinch-primary-color-contrast`, else `white`; #2208).

### NavLink

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `description` | `String` | `""` | |
| `href` | `String` | `""` | |
| `active` | `bool` | `false` | |
| `active_fn` | `Option<ReactiveBool>` | `None` | Reactive active binding (auto-wrapped) |
| `variant` | `String` | `""` | "light", "filled", "subtle" |
| `color` | `String` | `""` | |
| `left_section` | `Option<TablerIcon>` | `None` | |
| `right_section` | `Option<TablerIcon>` | `None` | With children it takes the chevron's place, and turns with it |
| `chevron_icon` | `Option<TablerIcon>` | `None` | The expand chevron, in place of the built-in one (points right, turns 90° open) |
| `disable_right_section_rotation` | `bool` | `false` | Keeps the chevron or right section still when open |
| `label_fn` | `Option<SectionRenderer>` | `None` | Escape hatch: renders the label slot (a badge, a count) in place of `label` |
| `disabled` | `bool` | `false` | No click at all, from mouse or keyboard; an `<a>` gets `aria-disabled="true"` and `tabindex="-1"` |
| `children_offset` | `String` | `""` | Indentation for nested NavLinks |
| `opened` | `bool` | `false` | Nested section starts expanded |
| `default_opened` | `bool` | `false` | Same as `opened` |
| `opened_fn` | `Option<ReactiveBool>` | `None` | Controlled open state: the children follow the getter, a click only calls `on_opened_change` |
| `on_opened_change` | `Option<ValueCallback<bool>>` | `None` | Called with the new state when a click toggles |
| `no_wrap` | `bool` | `false` | |
| `onclick` | `Option<Callback>` | `None` | Runs before the toggle |

With children, a click toggles them (#2192; it used to set the first class and
nothing more), and the control carries `aria-expanded`. Open children are as tall
as their content (a fixed `max-height: 1000px` used to clip a longer list);
closed, the container is `display: none`, as a closed `<details>` is, so Tab
skips them. Open and close are instant.

### Stepper

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `active` | `u32` | `0` | Active step index. Every step takes its state from its position against this — before it completed, at it in progress, after it inactive (#709) — unless it named a `state` of its own. A step that arrives later is stated as it lands, and so are the steps it displaced (#716); a step *removed*, or moved out to another stepper, renumbers and restates the ones behind it too (#745). As a closure (`active: {\|\| sig.get()}`) it re-renders the stepper and re-derives |
| `size` | `String` | `""` | |
| `orientation` | `String` | `""` | "horizontal", "vertical" |
| `color` | `String` | `""` | |
| `radius` | `String` | `""` | |
| `icon_size` | `String` | `""` | |
| `allow_next_steps_select` | `bool` | `false` | Makes each step past `active` clickable (#707), a step that arrives later included (#716). Grants only: a step's own `allow_step_click` / `allow_step_select` is never taken away. With no `on_step_click` set, this grants only the class — exactly as before #737 |
| `on_step_click` | `Option<ValueCallback<u32>>` | `None` | Fired with a step's 0-based position when it is clicked or activated (Enter/Space) on a step the stepper considers reachable (#737). Mantine's default: a strictly **completed** step (`position < active`) is clickable without `allow_next_steps_select`; the active step itself and every step past it need that flag or its own `allow_step_click`/`allow_step_select` (Mantine's active state is `'stepProgress'`, not `'stepCompleted'`, so it is not reachable by default either). `Stepper` does not move `active` itself — the caller does, from this callback, as `Tabs` moves its own selection. The index is read from the step's current position **at click time**, not baked in when the handler was wired (#714's pattern), since a later insertion or removal can renumber a step (#716, #745) — and the clickable class is removed the moment a shift makes a step unreachable, unless the step's own ask keeps it. A step moved into another `Stepper` calls **that** stepper's callback, with its position there (#1428); moved into one with no `on_step_click` it is no longer wired (no `data-rid`, `tabindex` or `role`), and keeps the clickable class only if it asked for it itself or that stepper's `allow_next_steps_select` grants it. A wired step moved out of every stepper keeps its wiring (#1453) |
| `completed_icon` | `Option<TablerIcon>` | `None` | Default completed icon for the steps that set none (#707); the step's own wins, and a step that arrives later takes this one as it lands (#716) |
| `progress_icon` | `Option<TablerIcon>` | `None` | Default in-progress icon for the steps that set none (#707). It stands in for the *`progress_icon`* the step did not set, so it outranks that step's plain `icon`. A step that arrives later takes it as it lands (#716) |
| `content_for_active_only` | `bool` | `true` | Shows only the active step's content, in the `.rinch-stepper__content` region below the steps (#2195, Mantine's layout). `false` moves no step's content: every step shows its own content inside the step, under its label (a vertical stepper reads as a timeline; a horizontal step is at least as wide as its content), and the stepper carries `rinch-stepper--content-in-steps` (hide some steps' content with your own rule, e.g. `.rinch-stepper__step--inactive .rinch-stepper__step-content { display: none }`). The completed block shows below the steps past the last one either way |

**StepperStep:**

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `label` | `String` | `""` | |
| `description` | `String` | `""` | |
| `label_section` | `Option<SectionRenderer>` | `None` | Renders the label as nodes, in place of `label`, inside `.rinch-stepper__step-label` (#2195) |
| `description_section` | `Option<SectionRenderer>` | `None` | Renders the description as nodes, in place of `description`, inside `.rinch-stepper__step-description` (#2195) |
| `icon` | `Option<TablerIcon>` | `None` | Default icon |
| `icon_section` | `Option<SectionRenderer>` | `None` | Renders the icon as nodes (an avatar, a styled number), in place of `icon` or the step number (#2195). Same slot as `icon`: drawn while inactive, and in progress unless a progress icon applies; a completed step draws its completed icon |
| `completed_icon` | `Option<TablerIcon>` | `None` | Per-step override |
| `progress_icon` | `Option<TablerIcon>` | `None` | Per-step override |
| `allow_step_click` | `bool` | `false` | Grants this step the clickable class regardless of its position against `active`. With `Stepper::on_step_click` set, also grants the wiring (handler, `tabindex="0"`, `data-rid`) unless `disabled` is set (#737) |
| `allow_step_select` | `bool` | `false` | The same grant as `allow_step_click` — Mantine keeps both names, so rinch does too |
| `loading` | `bool` | `false` | The icon box draws the shared `Loader` (in `.rinch-stepper__loader`) in place of its icon |
| `loader_type` | `String` | `""` | The loader drawn while `loading`: "oval", "bars", "dots". Empty uses the app's `LoaderDefaults` (which can also give a custom loader), then oval |
| `disabled` | `bool` | `false` | Never clickable, never focusable, whatever else grants it (#737). Its icon, `label` and `description` say so to assistive technology with `aria-disabled="true"`; a button in its content, or in an icon, label or description section, stays enabled |
| `state` | `String` | `""` | `"completed"` or `"progress"`; anything else is inactive. Leave it unset and the parent `Stepper` derives it from this step's position against `active` (#709). Set it to override that for this one step: what a step names, it keeps |
| `step` | `Option<u32>` | `None` | Step index, 0-based. Set by the parent `Stepper` from this step's position unless named here, in which case that is the index shown — and the number in the icon box, one higher. An index named here changes the label, **not** the position the state derives from |

**Step content (#2195).** A `StepperStep`'s children are its content. The
stepper shows the content of the step at `active` in a `.rinch-stepper__content`
region **below** the row of steps, as Mantine does; the other steps' content
stays inside their steps, hidden. The content is moved, not copied (its effects
and handlers are the ones it rendered with), and goes back into its step when
another step becomes the active one or the step leaves the stepper; a step that
is discarded (a `for` row going) takes its shown content with it. To keep every
step's content inside its step instead, set `content_for_active_only: false`
(above). Restyle the
region with `.rinch-stepper__content` and the shown content with
`.rinch-stepper__content > .rinch-stepper__step-content` (padded
`--rinch-spacing-md` on top; a step with no children shows nothing).

The filled icons' glyph colour is `--rinch-stepper-icon-text` (default: the
`color` prop's contrast, `--rinch-stepper-contrast`, else the theme's
`--rinch-primary-color-contrast`; #2208)
and the progress step's ring is `--rinch-stepper-ring` (a `box-shadow` value;
`none` drops it).

**StepperCompleted:** No props.

`StepperCompleted` is shown only once `active` is past the last step (`active
>=` the number of steps), in the content region in place of a step's content
(Mantine's `Stepper.Completed`, #2195); before that it is hidden, so it needs no
`if` around it. The stepper keeps it in the region either way (the region
carries `rinch-stepper__content--completed` while it shows). Outside a
`Stepper` it renders as is.

`StepperCompleted` is **not a position** (issue #741): it is what the stepper
shows *instead of* a step's content once they are all done. The parent's step walk skips
it, so a `StepperStep` placed **inside** it keeps the index and state it rendered
itself with, and a whole `Stepper` nested inside it keeps its own.

It is a skip and **not** a full stop, so the count runs straight across the block
and a step placed *after* it is numbered like any other. Mantine writes
`Stepper.Completed` last by convention but does not require it: a stepper whose
completed block comes first still derives all of its steps.

### Tree

Custom Default: `level_offset` defaults to `"md"`, `expand_on_click` defaults to `true`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `data` | `Vec<TreeNodeData>` | `[]` | Tree data |
| `tree` | `Option<UseTreeReturn>` | `None` | State from `UseTreeReturn::new()` |
| `level_offset` | `String` | **`"md"`** | Indentation per level |
| `expand_on_click` | `bool` | **`true`** | Click expands/collapses |
| `select_on_click` | `bool` | `false` | Click selects |
| `render_node` | `Option<RenderTreeNode>` | `None` | Custom node renderer |
| `onselect` | `Option<ValueCallback<String>>` | `None` | A row was selected: by a plain click or Enter, by Space, or by the cursor in a single-select tree with `keyboard`. Not by a Ctrl-click or a Shift run |
| `onexpand` | `Option<ValueCallback<String>>` | `None` | |
| `oncollapse` | `Option<ValueCallback<String>>` | `None` | |
| `data_source` | `Option<Rc<dyn Fn() -> Vec<TreeNodeData>>>` | `None` | Reactive data source — when provided, root nodes update when this changes |
| `indent` | `Option<f32>` | `None` | Indentation per level in pixels; overrides `level_offset`. Also the unit the pointer's column is read in when a drag picks a depth. Without it the tree measures one level's width from its rendered rows, once per drag |
| `draggable` | `bool` | `false` | Rows drag before, into or after other rows (needs `tree`). Only a draggable tree's rows are `position: relative` |
| `drag_values` | `Option<DragValues>` | `None` | What a drag from a row carries (its own value when not given), e.g. the whole selection or app ids. In a `multiple` tree it is called for each row the drag or key move takes (the selected rows when the pressed row is one of several), each value kept once. It never decides which rows a key move moves |
| `judge_drop` | `Option<JudgeDrop>` | `None` | The app's verdict on each drop on offer; a refused drop is drawn in the error color and not delivered. Allowed when not given |
| `accepts_children` | `Option<AcceptsChildren>` | `None` | Which rows take children by a drop. A row that does not has no "inside": its top half is before it, its bottom half after it, and hovering never expands it. Every row takes children when not given |
| `ondropchange` | `Option<ValueCallback<Option<(TreeDrop, DropVerdict)>>>` | `None` | The drop on offer and its verdict, each time it changes; `None` when none is on offer (over a row that offers none, once the pointer has left the rows, at the drag's end). Moving from one row onto the next reports only the next row's drop |
| `ondrop` | `Option<ValueCallback<TreeDrop>>` | `None` | An allowed drop, at the release |
| `ondragstart` | `Option<ValueCallback<Vec<String>>>` | `None` | A drag from a row started, carrying these values |
| `ondragend` | `Option<ValueCallback<()>>` | `None` | The drag ended, dropped anywhere or cancelled; after any drop |
| `hover_expand_ms` | `u32` | **`600`** | How long a drag rests inside a collapsed row with children before it expands; `0` never expands |
| `guides` | `bool` | `false` | A faint line down each expanded row's children, at `--tree-guide-offset` |
| `keyboard` | `bool` | `false` | Keyboard navigation (needs `tree`): a cursor moved by the arrows, Home/End, Right/Left (expand or step in, collapse or step out), `*` (expand the cursor row's siblings) and type-ahead. The tree is one Tab stop (roving tabindex). It takes no Ctrl, Cmd or Alt chord and neither PageUp nor PageDown (#3062): an app that wants Ctrl+A or paging binds it in `handle_key` |
| `handle_key` | `Option<TreeKeyHandler>` | `None` | Every key a row of the tree gets, before the tree's own; `true` consumes it |
| `oncursor` | `Option<ValueCallback<String>>` | `None` | The cursor came to rest on a row, `cursor_delay_ms` after the last move |
| `cursor_delay_ms` | `u32` | **`120`** | How long the cursor rests before `oncursor`; `0` reports every move at once |
| `label_of` | `Option<LabelOf>` | `None` | The text type-ahead matches for a row (its label when not given) |
| `onselectionchange` | `Option<ValueCallback<Vec<String>>>` | `None` | The selection, top to bottom, each time a click or a key changes it, in a `multiple` tree only (see [Selecting several rows](components.md#selecting-several-rows)). Not called when nothing changed; a value whose row left the data is not reported |
| `virtualize` | `bool` | `false` | Draw only the rows near the view (needs `tree`); the tree becomes its own scroll container and needs a bounded height. See [Large trees](components.md#large-trees-virtualize) |
| `row_height` | `f32` | **`41.7`** | Every row's height in pixels under `virtualize` (a stock row's height); set it when `render_node` or a theme changes the rows' height. Below 1px, or not a number, it is taken as the default |
| `overscan` | `usize` | **`8`** | How many rows `virtualize` draws beyond the view on either side |

`drag_values`, `judge_drop`, `accepts_children`, `handle_key` and `label_of`
are `Rc` closures and are not `on*` props, so `rsx!` does not wrap them:
write `judge_drop: Some(Rc::new(|drop: &TreeDrop| …))`.

**Drop types:**

- `TreeDrop { dragged: Vec<String>, parent: Option<String>, slot: TreeSlot, over: String, zone: DropZone }` — where the dragged rows would land. `dragged` is in the order the drag started with (as `drag_values` returned it), not tree order. `parent` is `None` for the top level. `over` and `zone` are the row under the pointer and the part of it.
- `TreeSlot` — `First`, `Last`, or `After(value)`: an anchor among `parent`'s children, not an index. `After(v)` can name a dragged row (a drop that leaves it where it is); it is delivered as allowed unless `judge_drop` refuses it.
- `DropZone` — `Before`, `Inside`, `After`: the top quarter, middle half and bottom quarter of a row (halves without `Inside` for a row `accepts_children` refuses).
- `DropVerdict` — `Allowed` or `Refused`. A drop into a dragged row's own subtree is always refused.
- `DragValues` = `Rc<dyn Fn(&str) -> Vec<String>>`, `JudgeDrop` = `Rc<dyn Fn(&TreeDrop) -> DropVerdict>`, `AcceptsChildren` = `Rc<dyn Fn(&TreeNodeData) -> bool>`.

A draggable row's click (select, expand) runs on the release, once the drag
has failed to start, on both backends. It is the click of what was pressed:
the chevron expands without selecting the row.
Pressed on one part and released on another, it is a click on what holds both.
If the row is rendered again (its elements replaced or moved, not just their
text) while the mouse button is down, nothing is clicked, as in Chrome; a
finger clicks what is under it as it lifts.

**Keyboard types:**

- `TreeKey { key, ctrl, shift, alt, meta, cursor, parent, above, below }` — a key a row got, offered to `handle_key`: the key as `KeyEventData::key` names it, the cursor row, its parent (`None` at the top level), and the rows drawn right above and below it — or, when the cursor row is one of several selected rows of a `multiple` tree, the rows drawn right above and below that block.
- `TreeKey::carried() -> &[String]` — what a key move acts on: the selection top to bottom when the cursor row is one of several selected rows (rows inside other selected rows left out), the cursor row alone otherwise; through `drag_values` when it is set (called for each of those rows, each value kept once).
- `TreeKey::drop_for(TreeMove) -> Option<TreeDrop>` — the drop a structural move would be, carrying `carried()`: the rows moved are the cursor row, or the selected rows in tree order when it is one of several (never what `drag_values` names), as one block (several rows must share a parent, else `None`; `Up` goes before the row above the first, `Down` after the row below the last), for the app to deliver as it delivers a dropped one. `None` when there is nowhere to go, and whenever a drag would refuse the same drop: into a row `accepts_children` refuses, into a carried row or its subtree, or refused by `judge_drop`.
- `TreeMove` — `Indent` (into the previous sibling, last), `Outdent` (out of the parent, right after it), `Up` (before the previous sibling), `Down` (after the next sibling). `#[non_exhaustive]`.
- `TreeKeyHandler` = `Rc<dyn Fn(&TreeKey) -> bool>`, `LabelOf` = `Rc<dyn Fn(&str) -> String>`.
- `TreeController::set_selection(values)` — make exactly these rows the selection (from code; `onselectionchange` is not called).
- `TreeController::set_anchor(Option<&str>)` / `anchor()` — set, clear or read the row the next Shift run (Shift-click, Shift with a move key, Shift+Space) starts at; no selection change and no callback. A value not in the data behaves as a deleted anchor (the run starts at the cursor or clicked row).
- `UseTreeReturn::cursor: Signal<Option<String>>`; `TreeController::set_cursor(value)` (when a row of the tree has the keyboard, it moves to the cursor row), `cursor()`, and `focus()` (gives the cursor row, or the first row, the keyboard).

**TreeNodeData:** `value: String`, `label: String`, `children: Vec<TreeNodeData>`, `disabled: bool`, `icon: Option<TablerIcon>`, `payload: Option<Rc<dyn Any>>`.

### SortableList, SortableItem, SortableHandle

Lists whose items drag within and between lists of the same `group`, by
pointer, or by keyboard in a list with `keyboard` on (guide: [Sortable Lists](sortable.md)).

**SortableList** — a flex row or column of items.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `group` | `String` | `""` | The kind of thing the list holds. A drag only targets lists of its own group, so nested lists of other groups never fight |
| `id` | `String` | `""` | The list's id, as `SortMove::from_list` / `to_list` name it |
| `axis` | `SortAxis` | `Vertical` | `Vertical` or `Horizontal`: which way the items run, and which axis the place is read along |
| `label` | `String` | `""` | The list's name in keyboard announcements (its `id` when empty) |
| `disabled` | `bool` | `false` | Read-only: no drag starts from its items, none lands in it, no lift |
| `keyboard` | `bool` | `false` | The keyboard drag (#3062): each item is a Tab stop (`tabindex="0"` unless the app set one) described by `aria-description`, the lift keys lift, the arrows move (into any list of the group), the lift key drops, Escape cancels. Off, the list takes no key and its items are Tab stops only if the app gives them a `tabindex` |
| `lift_keys` | `Vec<String>` | `[]` | In a `keyboard` list, the `KeyEventData::key` values that lift and drop; Space and Enter when empty (`vec![" ".into()]` leaves Enter to the app) |
| `judge` | `Option<SortJudge>` | `None` | Whether a move into this list may happen, asked live for every place on offer and again at the drop; a refusal's reason is drawn at the caret. Accepted when not given |
| `ondrop` | `Option<ValueCallback<SortMove>>` | `None` | An accepted drop into this list. The component moves nothing: the app applies it to its data |
| `ondropchange` | `Option<ValueCallback<Option<(SortMove, SortVerdict)>>>` | `None` | For a drag that started in this list: the move on offer and its verdict each time it changes; `None` when nothing is on offer and when the drag ends |
| `drag_keys` | `Option<SortKeys>` | `None` | What a drag from an item of this list carries, in order (a selection). The item alone when not given, or when the answer leaves the item out. Not checked against any list; `from_list` names the pressed item's list only |
| `preview` | `SortPreview` | `Clone` | What follows the pointer in a drag from this list: `Clone` (a translucent copy at the grab offset), `None`, `Snapshot` (the runtime's picture; desktop only), `Custom(SortPreviewFn)` |
| `indicator` | `SortIndicator` | `Caret` | How a place in this list is shown: `Caret`, `Gap` (the items slide apart), `Both`, `None`. A refused place never opens a gap |
| `slot` | `bool` | `false` | With a gap (`Gap` or `Both`): a box the size of what is carried where the drop lands, drawn only as `--rinch-sortable-slot-background` / `-border` / `-radius` style it. The list's own `::before` (positioned) or `::after` (in flow at its end), so no item's overflow clips it; off, a drag writes nothing of it and changes no layout. See [Sortable](sortable.md) |
| `source` | `SortSource` | `Unchanged` | How this list's items look while a pointer drags them: `Unchanged`, `Dim`, `Collapse` (hidden, followers slide over), `Hide` |

**SortableItem** — one item; a Tab stop in a `keyboard` list (`tabindex="0"`), not otherwise.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `value` | `String` | `""` | The item's key. (In a `for`, `key:` is the loop's key; give both) |
| `handle` | `bool` | `false` | Drag only by a `SortableHandle` inside the item. The whole item drags otherwise |
| `label` | `String` | `""` | The item's name in keyboard announcements (its key when empty) |
| `disabled` | `bool` | `false` | No drag source (no `draggable`, no lift); it keeps its place and takes drops around it |

**SortableHandle** — the part of a `handle: true` item a pointer drags it by. No props.

`judge` and `drag_keys` are `Rc` closures, not `on*` props: write
`judge: Some(Rc::new(|m: &SortMove| …) as SortJudge)`.

**Types:**

- `SortMove { group, keys: Vec<String>, from_list, to_list, place: SortPlace }`.
- `SortPlace { after: Option<String>, before: Option<String>, index: usize }` — the carried items' neighbours by key once they are taken out of `to_list`; `is_first()` (no `after`), `is_last()` (no `before`); both `None` in an empty list. Settled again at the drop: found by `after`, with `before` and `index` read off the list as it is then.
- `SortVerdict` — `Accept` or `Refuse(reason)`; `is_accept()`.
- `SortAxis` — `Vertical` (default), `Horizontal`.
- `SortJudge` = `Rc<dyn Fn(&SortMove) -> SortVerdict>`, `SortKeys` = `Rc<dyn Fn(&str) -> Vec<String>>`.
- `sortable_drag_group() -> Option<String>` — the group of the drag in progress, pointer or keyboard.
- `SortPreviewFn` = `Rc<dyn Fn(&mut RenderScope, &str) -> NodeHandle>` (gets the dragged item's key).
- `sortable_drag() -> Option<SortDragState>` — reactive: `{ group, keys, source_key, from_list, keyboard, over: Option<SortTarget>, target: Option<SortTarget>, verdict: Option<SortVerdict> }`, `SortTarget { list, index }`.
- `sortable_drag_pointer() -> Option<SortPointer>` — reactive, pointer drags: `{ x, y, grab_x, grab_y, width, height }`.

**Custom properties** (inherited, with fallbacks; set them inline on a list —
see [Sortable Lists](sortable.md#styling)): `--rinch-sortable-gap`,
`-caret-color`, `-caret-size`, `-refused-color`, `-dragging-opacity`,
`-reflow-duration`, `-reflow-easing`, `-ghost-opacity`, `-ghost-tilt`,
`-ghost-scale`, `-ghost-shadow`, `-ghost-duration`, `-ghost-easing`,
`-ghost-z-index` (the `-ghost-` ones read where the item is),
`-reason-bg`, `-reason-color`, `-reason-font-size`, `-reason-radius`,
`-reason-inset`, `-reason-padding`, `-reason-white-space`, `-reason-max-width`
(each `--rinch-sortable-…`).

**Classes**:
`rinch-sortable` (`--vertical` / `--horizontal`, `--drop-into` and
`--refused` on an empty list on offer), `rinch-sortable__item` (`--grab`,
`--dragging`, `--lifted`, `--drop-before`, `--drop-after`,
`--drop-horizontal`, `--refused`), `rinch-sortable__reason`
(`--shown`, `--above`), `rinch-sortable__handle`, `rinch-sortable__live`.

---

## Window

### BorderlessWindow

Custom Default: `show_minimize`, `show_maximize`, `show_close` all default to `true`; `titlebar_height` to `36`.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `title` | `String` | `""` | Window title in titlebar, plain text in `--rinch-titlebar-text` (in the inline menu row too, `.rinch-borderlesswindow__brand`; it was a fixed rainbow there before #2196) |
| `title_section` | `Option<SectionRenderer>` | `None` | Renders the title as nodes (a logo, coloured text) in place of `title`, in the same element (#2196) |
| `controls_layout` | `Option<WindowControlsLayout>` | `None` | Which controls go at which end, in order (#2196). `None` follows the platform (`WindowControlsLayout::platform()`): macOS close/minimize/zoom on the left; Linux the desktop's own layout (GNOME `button-layout` via `gsettings` on a GNOME-family desktop, else `gtk-decoration-layout` in `~/.config/gtk-3.0/settings.ini`, which KDE writes; GNOME's stock `appmenu:close` is a close button alone), falling back to Windows' order; minimize/maximize/close on the right elsewhere. Build one with `WindowControlsLayout::windows()` / `macos()`, by fields, or from GTK syntax: `"close,minimize,maximize:".parse().unwrap()`. `show_*` still hides a control |
| `titlebar_height` | `u32` | **`36`** | Titlebar height in px (#2196): written as `--rinch-titlebar-height`, which sizes the titlebar, the control buttons and the inline menu row, and counted into `--rinch-window-top-inset`; a below-titlebar menu bar is placed under it. Change it here, not in CSS, or the inset does not follow |
| `radius` | `String` | `""` | Corner radius (none, xs, sm, md, lg, xl) |
| `show_minimize` | `bool` | **`true`** | |
| `show_maximize` | `bool` | **`true`** | |
| `show_close` | `bool` | **`true`** | |
| `left_section` | `Option<SectionRenderer>` | `None` | Custom titlebar left content |
| `right_section` | `Option<SectionRenderer>` | `None` | Custom content before controls |
| `on_minimize` | `Option<Callback>` | `None` | |
| `on_maximize` | `Option<Callback>` | `None` | |
| `on_close` | `Option<Callback>` | `None` | |

### FloatingPanel

A draggable, resizable floating panel for desktop app patterns — tool panels,
property inspectors, floating toolbars. Position and size are controlled via
`Signal<f32>` props (each defaults to an internal signal when not given —
`x`/`y` default to `50.0`, `width` to `300.0`, `height` to `200.0`); the panel
writes back to them during drag/resize.

| Prop | Type | Default | Description |
|------|------|---------|-------------|
| `title` | `String` | `""` | Displayed in the panel header; header renders no title span when empty |
| `x` | `Option<Signal<f32>>` | `None` | X position (viewport px) |
| `y` | `Option<Signal<f32>>` | `None` | Y position (viewport px) |
| `width` | `Option<Signal<f32>>` | `None` | Width (viewport px) |
| `height` | `Option<Signal<f32>>` | `None` | Height (viewport px) |
| `min_width` | `Option<f32>` | `None` | Minimum width constraint (falls back to `200.0`) |
| `min_height` | `Option<f32>` | `None` | Minimum height constraint (falls back to `100.0`) |
| `resizable` | `bool` | **`true`** | Whether the panel can be resized |
| `on_close` | `Option<Callback>` | `None` | Shows a close button in the header when set |

```rust
let x = Signal::new(100.0);
let y = Signal::new(100.0);
let w = Signal::new(300.0);
let h = Signal::new(200.0);

rsx! {
    FloatingPanel {
        title: "Properties",
        x: x,
        y: y,
        width: w,
        height: h,
        on_close: move || { /* hide panel */ },
        div { "Panel content here" }
    }
}
```

---

## Callback Types Reference

| Type | Signature | Used By |
|------|-----------|---------|
| `Callback` | `Rc<dyn Fn()>` | onclick, onclose, onsubmit, onchange (toggle) |
| `InputCallback` | `Rc<dyn Fn(String)>` | oninput, onchange (value) |
| `ValueCallback<T>` | `Rc<dyn Fn(T)>` | Slider (`f64`), Pagination (`u32`), Tree (`String`) |
| `ReactiveBool` | `Rc<dyn Fn() -> bool>` | checked_fn, active_fn, opened_fn, visible_fn |
| `ReactiveString` | `Rc<dyn Fn() -> String>` | value_fn |
| `ReactiveF32` | `Rc<dyn Fn() -> f32>` | Progress value_fn |
| `SectionRenderer` | `Rc<dyn Fn(&mut RenderScope) -> NodeHandle>` | BorderlessWindow sections and `title_section`, StepperStep `*_section`, Modal `footer`, custom loaders |

All callback/reactive props are auto-wrapped by the `rsx!` macro — just pass closures directly, do not wrap in `Some(...)` or `Rc::new(...)`.
