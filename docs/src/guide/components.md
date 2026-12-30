# Components

Rinch provides a comprehensive component library with 60+ styled, themeable UI components inspired by [Mantine](https://mantine.dev/). Enable with the `components` feature (which also enables `theme`):

```toml
[dependencies]
rinch = { workspace = true, features = ["desktop", "components", "theme"] }
```

> **Note:** The workspace dependency uses `default-features = false`, so features must be listed explicitly:
> - `"desktop"` — enables `run()`, window management, and the software renderer (tiny-skia)
> - `"gpu"` — adds GPU rendering via Vello/wgpu beside the software renderer, chosen at run time (a default feature of `rinch`, so a git or crates.io dependency has it unless it sets `default-features = false`; the workspace dependency does, so name it here)
> - `"components"` — enables the component library (Button, TextInput, Stack, etc.)
> - `"theme"` — enables automatic theme CSS loading and CSS variables

## Using Components

Components are used directly in RSX with a declarative syntax:

```rust
use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    rsx! {
        Stack { gap: "md",
            Title { order: 1, "Welcome" }
            Text { size: "lg", color: "dimmed", "Get started with Rinch components." }

            Group { gap: "sm",
                Button { variant: "filled", "Get Started" }
                Button { variant: "outline", "Learn More" }
            }
        }
    }
}

fn main() {
    let theme = ThemeProviderProps {
        primary_color: Some("cyan".into()),
        ..Default::default()
    };
    App::new(app)
        .title("My App")
        .size(800, 600)
        .theme(theme)
        .run();
}
```

## Component Categories

### Layout Components

| Component | Description |
|-----------|-------------|
| `Stack` | Vertical flex container with spacing |
| `Group` | Horizontal flex container with spacing |
| `Container` | Centered max-width container |
| `Center` | Center content horizontally/vertically |
| `Space` | Empty space component |

```rust
// Stack - vertical layout
Stack { gap: "md",
    Text { "Item 1" }
    Text { "Item 2" }
}

// Group - horizontal layout
Group { gap: "sm", justify: "space-between",
    Button { "Left" }
    Button { "Right" }
}

// Center content
Center {
    Loader {}
}

// Add spacing
Space { h: "xl" }  // height
Space { w: "md" }  // width
```

### Buttons

| Component | Description |
|-----------|-------------|
| `Button` | Clickable button with variants |
| `ActionIcon` | Icon-only button |
| `CloseButton` | Dismiss/close button |

```rust
// Button variants
Button { variant: "filled", "Primary" }
Button { variant: "outline", "Secondary" }
Button { variant: "light", "Light" }
Button { variant: "subtle", "Subtle" }

// Button sizes
Button { size: "xs", "Extra Small" }
Button { size: "sm", "Small" }
Button { size: "md", "Medium" }  // default
Button { size: "lg", "Large" }
Button { size: "xl", "Extra Large" }

// Button colors
Button { color: "red", "Delete" }
Button { color: "green", "Success" }
Button { color: "#7c3aed", "Raw colour" }

// Button states
Button { disabled: true, "Disabled" }
Button { loading: true, "Saving" }            // label hidden, Loader drawn over it
Button { loading: true, loader_type: "dots", "Saving" }
Button { r#type: "button", "Not a submit" }   // empty type = HTML's submit
Button { full_width: true, "Full Width" }

// With click handler
Button { onclick: move || count.update(|n| *n += 1), "Click Me" }

// ActionIcon - for icon buttons
ActionIcon { variant: "filled", "+" }
ActionIcon { size: "lg", variant: "light", "?" }

// CloseButton
CloseButton { onclick: move || modal_open.set(false) }
```

### Form Inputs

| Component | Description |
|-----------|-------------|
| `TextInput` | Single-line text input |
| `Textarea` | Multi-line text input |
| `PasswordInput` | Password field with visibility toggle |
| `NumberInput` | Numeric input with controls |
| `Checkbox` | Checkbox input |
| `Switch` | Toggle switch |
| `Select` | Dropdown select |
| `Radio` / `RadioGroup` | Radio buttons |
| `Slider` | Range input slider |
| `Fieldset` | Grouped form fields |

Text fields (`TextInput`, `Textarea`, `PasswordInput`, any `<input>` or
`<textarea>`) select with the mouse as a browser's do: drag to select (the
field scrolls while the pointer is held past its edge), double-click for a
word, triple-click for the line of a `TextInput` or the paragraph of a
`Textarea`, and Shift+click to extend the selection.

```rust
// TextInput with label and description
TextInput {
    label: "Email",
    placeholder: "you@example.com",
    description: "We'll never share your email."
}

// TextInput with error
TextInput {
    label: "Password",
    input_type: "password",
    error: "Password must be at least 8 characters"
}

// Controlled input (value_fn + oninput)
let input_text = Signal::new(String::new());
TextInput {
    placeholder: "Type here...",
    value_fn: move || input_text.get(),
    oninput: move |value: String| input_text.set(value),
}

// TextInput with onsubmit (fires on Enter key)
let search = Signal::new(String::new());
TextInput {
    placeholder: "Search...",
    value_fn: move || search.get(),
    oninput: move |value: String| search.set(value),
    onsubmit: move || println!("Searching: {}", search.get()),
}

// PasswordInput with visibility toggle
PasswordInput {
    label: "Password",
    placeholder: "Enter password"
}

// Sign-in fields a password manager can fill: `autocomplete` writes the
// field's HTML attribute (#3028). Empty (the default) writes none, the
// browser's default. TextInput, Textarea, PasswordInput, NumberInput and
// ColorInput all take it; ColorInput defaults to "off", since its picker
// opens where the browser's list would.
TextInput { label: "Username", autocomplete: "username" }
PasswordInput {
    label: "Password",
    autocomplete: "current-password",
    // Enter submits, as in a TextInput (#3048).
    onsubmit: move || sign_in(),
}

// `inputmode` picks the on-screen keyboard on a phone (#3048): "numeric"
// brings up a digit pad. Empty (the default) writes no attribute, the
// browser's default; the same five components take it. On desktop it is
// kept on the element and changes nothing.
TextInput { label: "Code", autocomplete: "one-time-code", inputmode: "numeric" }
TextInput { label: "Phone", inputmode: "tel" }

// NumberInput — uncontrolled: the component owns the number, so the
// +/- steppers step, clamp to [min, max] and format it themselves,
// reporting each written value through `oninput` (#501)
NumberInput {
    label: "Quantity",
    value: Some(1.0),
    min: Some(0.0),
    step: Some(1.0)
}

// NumberInput — controlled: pass `value_fn` and the signal becomes the
// field's single write path; the steppers stay callback-only, so write
// the signal in `onincrement`/`ondecrement` (#264)
let quantity = Signal::new(1.0);
NumberInput {
    label: "Quantity",
    value_fn: move || quantity.get().to_string(),
    min: Some(0.0),
    step: Some(1.0),
    onincrement: move || quantity.update(|v| *v += 1.0),
    ondecrement: move || quantity.update(|v| *v = (*v - 1.0).max(0.0))
}

// Textarea
Textarea {
    label: "Description",
    placeholder: "Enter your message...",
    min_rows: 4          // visible rows; defaults to 2
}

// Checkbox
let checked = Signal::new(false);
Checkbox {
    label: "Accept terms",
    checked: checked.get(),
    onchange: move || checked.update(|v| *v = !*v)
}

// Switch
Switch {
    label: "Enable notifications",
    checked: enabled.get(),
    onchange: move || enabled.update(|v| *v = !*v)
}

// Select
Select {
    label: "Country",
    placeholder: "Select a country",
    option { value: "us", "United States" }
    option { value: "uk", "United Kingdom" }
    option { value: "ca", "Canada" }
}

// RadioGroup
RadioGroup { label: "Plan",
    Radio { value: "free", label: "Free" }
    Radio { value: "pro", label: "Pro" }
    Radio { value: "enterprise", label: "Enterprise" }
}

// Slider
Slider { color: "cyan" }

// Fieldset
Fieldset { legend: "Personal Info",
    Stack { gap: "sm",
        TextInput { placeholder: "First name" }
        TextInput { placeholder: "Last name" }
    }
}
```

### Typography

| Component | Description |
|-----------|-------------|
| `Text` | Text display with styling |
| `Title` | Heading text (h1-h6) |
| `Code` | Inline or block code |
| `Kbd` | Keyboard key |
| `Anchor` | Styled link |
| `Blockquote` | Styled quotation |
| `Mark` | Highlighted text |
| `Highlight` | Search text highlighting |

```rust
// Text sizes and weights
Text { size: "lg", weight: "bold", "Large Bold Text" }
Text { size: "sm", color: "dimmed", "Small dimmed text" }

// Titles (h1-h6)
Title { order: 1, "Main Heading" }
Title { order: 2, "Subheading" }
Title { order: 3, "Section Title" }

// Code
Text { "Run " Code { "npm install" } " to install." }
Code { block: true, "fn main() {\n    println!(\"Hello!\");\n}" }

// Keyboard keys
Group { gap: "xs",
    Kbd { "Ctrl" }
    Text { "+" }
    Kbd { "C" }
}

// Anchor (link)
Anchor { href: "https://example.com", "Visit site" }
Anchor { href: "#", underline: true, "Always underlined" }
Anchor { href: "/settings", onclick: move || route.set(Route::Settings), "Settings" }  // in-app routing

// Blockquote
Blockquote { cite: "— Albert Einstein",
    "Imagination is more important than knowledge."
}

// Mark (highlight)
Text { "This has " Mark { "marked text" } " inline." }
Mark { color: "teal", "teal" }  // teal-2 in the light scheme, a 25% teal tint in the dark

// Highlight (search highlighting)
Highlight { highlight: "quick brown", "The quick brown fox jumps" }
```

### Feedback

| Component | Description |
|-----------|-------------|
| `Alert` | User feedback messages |
| `Loader` | Loading spinner/indicator |
| `Progress` | Progress bar |
| `Skeleton` | Loading placeholder |
| `Tooltip` | CSS-only hover tooltip |

```rust
// Alert variants
Alert { color: "blue", title: "Info", "This is informational." }
Alert { color: "green", title: "Success", "Operation completed!" }
Alert { color: "yellow", title: "Warning", "Please review." }
Alert { color: "red", title: "Error", "Something went wrong." }

Alert { variant: "filled", color: "blue", "Filled style" }
Alert { variant: "light", color: "blue", "Light style" }
Alert { variant: "outline", color: "blue", "Outline style" }

// Loader
Loader {}
Loader { size: "lg", color: "cyan" }

// Progress
Progress { value: 40.0, color: "blue" }
Progress { value: 60.0, color: "green", striped: true }
Progress { value: 80.0, striped: true, animated: true }
Progress {}                        // no value: indeterminate, as <progress>
Progress { value: 0.3, max: 1.0 }

// Skeleton (loading placeholders)
Skeleton { height: "12px", width: "80%" }
Skeleton { height: "40px", width: "40px", circle: true }

// Tooltip
Tooltip { label: "This is a tooltip!",
    Button { "Hover me" }
}
Tooltip { label: "Top tooltip", position: "top",
    Button { "Top" }
}
```

#### The `title` attribute

For a plain advisory tooltip you do not need the component: any element with a
`title` attribute gets one, as in a browser.

```rust
button { title: "Delete the selected rows", "Delete" }
div { title: {|| format!("{} unread", unread.get())}, "Inbox" }
```

On a component, quote the name — `Button { "title": "Delete the selected
rows", "Delete" }` — and it is written on the component's root element (#1653);
a bare `title:` there is the component's own prop, which on `Alert`, `Modal`,
`Drawer` and others is a heading. `ActionIcon` and `CloseButton` take a bare
`title` prop that is the tooltip:

```rust
ActionIcon { icon: TablerIcon::Trash, title: "Delete", onclick: … }
Alert { title: "Heads up", "title": "Shown on hover", "Body" }
```

On `rinch-web` the browser shows it. On desktop (and in an embedded
`RinchContext`) rinch draws it (#1646):

- it shows after the pointer has **rested** for 500 ms (`TITLE_TOOLTIP_DELAY`)
  over the element or a descendant of it — the nearest `title` up the tree
  applies, and a `title=""` (or white space only) on a nearer element means
  *no* tooltip there, not its ancestor's, as HTML specifies (and Chrome 155
  does);
- it sits below and to the right of the pointer, and flips left of it or above
  it rather than leave the window; line feeds in the title break lines, and a
  line longer than 400px wraps;
- it hides when the pointer moves onto content under another `title` (or
  none), and on any press, wheel, key press, window blur, resize or the
  pointer leaving the window. After a press, wheel or key it stays hidden
  until the pointer reaches content under another `title`;
- it follows the attribute: changing `title` while it shows changes the text,
  removing it hides it;
- its colours are the theme's `--rinch-color-surface` (background),
  `--rinch-color-text` and `--rinch-color-border`, so a dark theme gets a dark
  tooltip, with light fallbacks without the theme; its font is
  `--rinch-font-family` (else `sans-serif`) at 12px.

It is painted over the frame, not added to the document, so showing it runs no
style or layout pass and it never appears in `dom_tree` or hit testing.
`App::new(app).title_tooltips(false)` turns it off (an embed host: see the
game-engine guide); it is off on Android, where there is no resting pointer.

In SVG, as in Chrome, a `title` *attribute* is no tooltip; an `<svg>`'s
`<title>` child is. (A `<title>` inside one of its shapes is not shown yet:
rinch hit-tests the `<svg>` as one box.)

Two places it is not a browser's: after a press it stays away over the same
element however far the pointer moves inside it (Chrome brings it back after a
larger move), and a `title` changed while it shows changes its text (Chrome
keeps the old text).

### Data Display

| Component | Description |
|-----------|-------------|
| `Avatar` | User avatar with image or initials |
| `Badge` | Small status indicator |
| `Card` / `CardSection` | Container with sections |
| `Paper` | Card-like container with shadow |
| `Divider` | Horizontal/vertical separator |
| `Image` | Responsive image with fallback |
| `List` / `ListItem` | Styled list |
| `Tree` | Hierarchical rows with expand/collapse, selection, drag-to-rearrange and keyboard navigation |
| `SortableList` | Items that drag within and between lists of one group (cards across columns, columns, lanes), with a live judge, a pointer-following preview, a caret or an animated gap, and an opt-in keyboard flow (`keyboard: true`) + `SortableItem`, `SortableHandle` — see [Sortable Lists](sortable.md) |

```rust
// Avatar
Avatar { name: "John Doe" }  // Shows "JD"
Avatar { size: "lg", color: "cyan", name: "Jane Smith" }
Avatar { src: "https://example.com/photo.jpg", name: "Jo Ng" }  // "JN" if the image fails
Avatar { "?" }  // children are the placeholder

// Badge
Badge { "New" }
Badge { variant: "light", color: "green", "Active" }
Badge { variant: "outline", color: "red", "Error" }
Badge { variant: "dot", "With dot" }

// Card
Card { shadow: "sm",
    CardSection { with_border: true,
        div { style: "padding: var(--rinch-spacing-sm);",
            Text { weight: "bold", "Card Title" }
        }
    }
    div { style: "padding: var(--rinch-spacing-md);",
        Text { "Card content goes here." }
    }
}

// Paper
Paper { shadow: "md", p: "lg",
    "Simple paper container"
}
Paper { shadow: "sm", p: "md", with_border: true,
    "Paper with border"
}

// Divider
Divider {}
Divider { label: "OR" }

// Image (local file or URL with image-network feature)
Image {
    src: "photo.png",
    width: "200",
    height: "150",
    fit: "cover",
    radius: "md",
    fallback_src: "missing.png",  // shown if `src` fails to load
}

// Avatar with image
Avatar { src: "photo.png", size: "lg" }

// List
List {
    ListItem { "First item" }
    ListItem { "Second item" }
    ListItem { "Third item" }
}
```

#### Rearranging a Tree by dragging

A `Tree` with `draggable: true` (and a `tree` state) makes every row a drag
source and a drop target. The Tree knows rows, not what they mean: it offers
a drop, the app judges it, and the app moves its own data when it arrives.

```rust
let tree = UseTreeReturn::new(UseTreeOptions::default());
let data = Signal::new(initial_rows());
rsx! {
    Tree {
        tree: Some(tree),
        data_source: Some(Rc::new(move || data.get())),
        draggable: true,
        // Only folders take children; a file splits into before / after.
        accepts_children: Some(Rc::new(|node: &TreeNodeData| node.has_children())),
        judge_drop: Some(Rc::new(|drop: &TreeDrop| {
            if drop.parent.as_deref() == Some("archive") { DropVerdict::Refused } else { DropVerdict::Allowed }
        })),
        ondrop: move |drop: TreeDrop| data.update(|rows| move_rows(rows, &drop)),
    }
}
```

- **Where a drop lands** follows the part of the row under the pointer: its
  top quarter is before it, its middle half inside it (last), its bottom
  quarter after it. After an expanded row with children is first inside it.
  A row `accepts_children` refuses has no inside: half before, half after.
- **Depth at the end of a group.** After the last row of a group, the
  pointer's column picks how far out the drop goes, which is how a drag
  outdents. The column is read in units of `indent` when it is set, and
  otherwise in the indent the tree measures from its rendered rows. A dragged
  row is placed as if collapsed, so its own bottom edge can take it out of its
  group even when it is expanded and last.
- **Drawing.** The row under the pointer draws the drop: a line before or
  after it at the depth the drop takes, or an outline for "inside"; a refused
  drop is drawn in the error color and is never delivered.
- **Reporting.** `ondropchange` reports the drop on offer each time it
  changes, for an app that says in words where the rows will land; `ondrop`
  delivers an allowed one. Resting inside a collapsed row with children
  expands it after `hover_expand_ms` (600 by default).

#### The Tree's keyboard

With `keyboard: true` (and a `tree` state) the Tree follows the WAI-ARIA
tree pattern. It is **one Tab stop**: the cursor row (the first row before
there is one) has `tabindex="0"` and every other row `-1`, so Tab moves into
the tree and out of it in one press. While one of its rows has the keyboard
(a click, Tab, or `TreeController::focus()`), the keys act from that row:

- Up/Down and Home/End move the cursor over the rows drawn;
  Right expands a closed row or steps into an open one; Left collapses an
  open row or steps out to the parent; `*` (Shift+8 or the numpad's)
  expands the cursor row's siblings; typed letters find the next row whose
  text starts with them (`label_of` gives that text when labels carry
  something else).
- **Selection.** In a single-select tree the selection follows the cursor,
  as a click would select: only with `select_on_click`, never a disabled row
  (the cursor can rest on one), and `onselect` is told. In a `multiple` tree
  a plain arrow selects nothing; Space toggles the cursor row; Shift with a
  move key, and Shift+Space, select the run of drawn rows from the **anchor**
  to the cursor row, replacing the selection; Enter adds the cursor row as a
  click would, keeping the rest. See *Selecting several rows* below.
- **Not the tree's** (#3062): no key with Ctrl, Cmd or Alt held, Ctrl+A
  (Cmd+A) included, and neither PageUp nor PageDown. They reach the app
  untouched; one that wants select-all or paging binds it in `handle_key`
  (with `TreeController::set_selection` and `set_cursor`).
- The cursor row takes the keyboard and is scrolled into view; `oncursor`
  tells the app once it has rested `cursor_delay_ms` (120), for an app that
  opens what the cursor is on without opening every row it passes.
- `handle_key` sees every key first. `TreeKey::drop_for(TreeMove::Indent)`
  (and `Outdent`, `Up`, `Down`) turns one into the `TreeDrop` a drag would
  make, refused exactly as the drag would refuse it, so keyboard moves are
  delivered by the same code as dropped ones:

```rust
Tree {
    tree: Some(tree),
    data_source: Some(Rc::new(move || data.get())),
    keyboard: true,
    select_on_click: true,
    handle_key: Some(Rc::new(move |key: &TreeKey| {
        if key.alt && key.shift && key.key == "ArrowUp" {
            if let Some(drop) = key.drop_for(TreeMove::Up) {
                data.update(|rows| move_rows(rows, &drop));
            }
            return true;
        }
        false
    })),
}
```

- Keys are the tree's only while one of its rows has the keyboard: a field
  inside a row (a rename box) keeps its own, and so does everything outside.
- A cursor row drawn again while it has the keyboard (its data changed, or
  the app moved it) gets the keyboard back. A cursor row the app deletes
  hands the cursor, and the keyboard, to the row drawn below it (above it at
  the end). The tree never takes the keyboard back from a field it went to
  in the meantime.
- The row that has the keyboard is the `treeitem`, carrying `aria-selected`,
  `aria-expanded`, `aria-level` and `aria-disabled`; its list item is
  `role="none"` and its group is `aria-owns`ed. A `multiple` tree is
  `aria-multiselectable`.
- The cursor row carries a ring (`rinch-tree__node-content--cursor`, an inset
  shadow) while the tree has the keyboard (`.rinch-tree--focused`), in place
  of the focus outline. The row an "inside" drop is drawn on keeps its
  outline, so a cursor row being dropped into shows both.

#### Selecting several rows

With `UseTreeOptions { multiple: true, .. }` and `select_on_click: true`:

- **A plain click** selects the row alone (and expands or collapses it under
  `expand_on_click`), and tells `onselect`. **Enter** on the cursor row does
  the same except that the row **joins** the selection instead of replacing
  it (as a click did in a `multiple` tree before #1598): a click is the
  pointer's way to start a new selection, Enter keeps the one built with
  the keyboard. **Ctrl- (Cmd-) click** adds or removes the row;
  **Shift-click** selects the run of drawn rows from the anchor to the
  clicked row, replacing the selection. Neither of those two expands,
  collapses or tells `onselect`.
- **The anchor** is the row last clicked, Ctrl-clicked, toggled with Space
  or entered with Enter — the row the user last acted on to select, not a
  row the cursor merely moved to. A Ctrl-click or Space that *unselects* a
  row still makes it the anchor (as in a desktop file manager), so the next
  Shift run starts there. An anchor the data no longer has is replaced by
  the cursor row (from the keyboard) or the clicked row (Shift-click); one
  hidden inside a collapsed row counts as its shown ancestor.
  `TreeController::set_anchor(Some(value))` sets it from code, and
  `set_anchor(None)` clears it; `anchor()` reads it. An app whose selection
  follows the cursor (it calls `set_selection([row])` from `oncursor`, the
  file-manager model) sets the anchor there too, or the next Shift run
  starts at the row last clicked. Setting it changes nothing else: no
  selection change and no callback. A value no row has behaves as a
  deleted anchor. The anchor lives on the `UseTreeReturn`, so it is kept
  when the `Tree` re-renders.
- The keys are the ones listed above; Shift+arrows move the cursor (and tell
  `oncursor`) as the plain arrows do.
- **Disabled rows** are never selected: a run leaves them out.
- **A collapse** by the chevron, Left, a row click or Enter unselects the
  rows it hides; a click or Enter that collapses and selects reports once,
  with the final selection. A collapse by the app
  (`TreeController::collapse`) does not unselect.
- `onselectionchange` gets the selection top to bottom each time a click or
  a key changes it (never when it did not change; a `multiple` tree only).
  A selected value whose row the app deleted is left out of the report, but
  the tree does not prune it from `UseTreeReturn::selected`.
  `TreeController::set_selection(values)` replaces the selection from code.
- Without `select_on_click` (#1601's rule for every tree), the selection is
  the app's: neither clicks nor keys select anything (Shift+arrows only move
  the cursor), and no collapse unselects.

**Moving a selection.** A drag from a selected row, and `TreeKey::drop_for`
from one, move the whole selection (top to bottom, rows inside other
selected rows left out). What they carry (`TreeDrop::dragged`,
`TreeKey::carried()`) goes through `drag_values` when it is set, called for
each moved row with each value kept once, so a `drag_values` that returns
the whole selection for any row carries it once. Which rows move is the
tree's own answer, never `drag_values`' (which may name app ids): the
cursor row alone, or the selected rows in tree order. A keyboard move moves
those rows as one block: they must share a parent (a selection spanning two
parents gives `None`, where a drag of the same rows is offered and
delivered), Up goes before the row above the first, Down after the row
below the last, and a block with gaps closes them (`b` and `d` moved Down
land after `e`). `TreeKey::above` and `below` are then the rows around the
block.

**Where this differs from the WAI-ARIA tree pattern:** Ctrl+A (optional in
the pattern) is not the tree's; Shift with an arrow selects the run
from the anchor (the desktop file-manager model), where the pattern's
recommended model toggles the next row and keeps the rest; Ctrl+Shift-click
toggles the row (Ctrl wins) rather than adding the run; a row Space or
Ctrl-click unselects still becomes the anchor, where the pattern runs
Shift+Space from the most recently *selected* row; and Ctrl+Shift+Home /
Ctrl+Shift+End (optional in the pattern) are not supported.

#### Large trees: `virtualize`

A tree of a thousand open rows is tens of thousands of elements, and each
costs memory and layout whether it is seen or not. With `virtualize: true`
(and a `tree` state) the Tree draws only the rows near its view: those it
shows, `overscan` rows (8) either side, the keyboard's cursor row (so it
keeps the keyboard when scrolled away) and the row a drag started from.
In a 400px tree, 1,000 open rows go from 4,034 elements to 79.

```rust
Tree {
    tree: Some(tree),
    data_source: Some(Rc::new(move || data.get())),
    virtualize: true,
    keyboard: true,
    // The tree scrolls itself: give it a height (or flex: 1; min-height: 0).
    style: "height: 100%",
}
```

- **The tree is its own scroll container** (`overflow-y: auto`): it must
  have a bounded height. Scrolling an ancestor of it does not move its
  window.
- **Every row is `row_height` tall** (41.7px, a stock row). A `render_node`
  or a theme that makes rows another height sets `row_height` to match;
  rows of different heights are not supported.
- The rows are flat: each is an absolutely placed `div.rinch-tree__node`
  (`role="none"`) inside one `li.rinch-tree__window` as tall as all of them,
  and carries `aria-level`, `aria-posinset` and `aria-setsize`, since its
  siblings are not all in the document.
- Everything else works as in a nested tree: a key that moves the cursor to
  a row not drawn scrolls it into view and draws it; a drag auto-scrolls
  the tree and drops on the rows that scroll in; selection, expanding and
  `render_node` are unchanged.
- Any scroll of the tree moves its window, an app's `set_scroll_top` on it
  included. A `row_height` below 1px is taken as the default.

It is off by default because it changes the tree's layout: it needs a
bounded height and fixed row heights, which a short tree or one with rows
of varying content does not want.

See the Tree section of [Component Props](component-props.md#tree) for every
prop and type.

### Navigation

| Component | Description |
|-----------|-------------|
| `Tabs` / `TabsList` / `Tab` / `TabsPanel` | Tab navigation |
| `Accordion` / `AccordionItem` / `AccordionControl` / `AccordionPanel` | Collapsible sections |
| `Breadcrumbs` / `BreadcrumbsItem` | Navigation trail |
| `Pagination` | Page navigation |
| `NavLink` | Navigation link with active state |
| `Stepper` / `StepperStep` / `StepperCompleted` | Step progress |

```rust
// Tabs
Tabs {
    TabsList {
        Tab { value: "gallery", "Gallery" }
        Tab { value: "messages", "Messages" }
        Tab { value: "settings", "Settings" }
    }
    TabsPanel { value: "gallery",
        Text { "Gallery content" }
    }
    TabsPanel { value: "messages",
        Text { "Messages content" }
    }
}

// Tab variants
Tabs { variant: "outline", /* ... */ }
Tabs { variant: "pills", /* ... */ }

// Accordion
Accordion {
    AccordionItem { value: "item-1",
        AccordionControl { "What is Rinch?" }
        AccordionPanel {
            Text { "A reactive GUI framework for Rust." }
        }
    }
    AccordionItem { value: "item-2",
        AccordionControl { "How do I get started?" }
        AccordionPanel {
            Text { "Add rinch to your Cargo.toml!" }
        }
    }
}

// Breadcrumbs. An item with `href` is a link, one with `onclick` routes by
// callback, and one with neither is the current page (`aria-current="page"`).
// The separator is any text, a Tabler icon (`separator_icon`) or a renderer
// (`separator_fn`).
Breadcrumbs {
    BreadcrumbsItem { href: "/", "Home" }
    BreadcrumbsItem { onclick: move || navigate("/products"), "Products" }
    BreadcrumbsItem { "Component" }
}
Breadcrumbs { separator: "›",
    BreadcrumbsItem { href: "/docs", "Docs" }
    BreadcrumbsItem { "API" }
}

// Pagination. Controls are labelled "First page", "Previous page", ...;
// translate them with `first_label`, `previous_label`, `next_label`,
// `last_label`, and the `<nav>` with `aria_label`.
Pagination {}
Pagination { with_edges: true, previous_label: "Page précédente", next_label: "Page suivante" }

// NavLink
NavLink { label: "Dashboard", active: true }
NavLink { label: "Settings", description: "App configuration" }
NavLink { label: "Disabled", disabled: true }
NavLink { label: "With handler", onclick: move || navigate("/page") }
// With children, a click opens and closes them; `opened_fn` +
// `on_opened_change` make it controlled.
NavLink { label: "Projects", default_opened: true,
    NavLink { label: "Rinch" }
    NavLink { label: "Pimble" }
}

// Stepper. Each step's state follows its position against `active`, and
// `{|| …}` makes the whole stepper follow the signal. A step's children are its
// content, shown below the steps while it is active (`content_for_active_only:
// false` keeps every step's content inside its step instead).
let step = Signal::new(1u32);
Stepper { active: {|| step.get()},
    StepperStep { label: "Account", description: "Create account" }
    StepperStep { label: "Verify", description: "Verify email" }
    StepperStep { label: "Complete", description: "Get started" }
}
```

### Overlays

| Component | Description |
|-----------|-------------|
| `Modal` | Dialog overlay |
| `Drawer` | Slide-out panel |
| `Notification` | Toast notification |
| `Popover` / `PopoverTarget` / `PopoverDropdown` | Positioned popup |
| `DropdownMenu` / `DropdownMenuTarget` / `DropdownMenuDropdown` / `DropdownMenuItem` | Dropdown menu |
| `HoverCard` / `HoverCardTarget` / `HoverCardDropdown` | Card on hover |
| `LoadingOverlay` | Loading overlay for containers |

`Modal`, `Drawer`, and the top-anchored `Notification` positions automatically
clear any window chrome rinch draws (the Linux in-app menu bar, the
`BorderlessWindow` titlebar) by offsetting with `--rinch-window-top-inset`. The
invisible click-catching backdrops behind `DropdownMenu` and `Select` deliberately
do not — they must catch clicks on the chrome too.

**`DropdownMenu` and `Popover` stay on screen.** Each open measures the dropdown
and, like Floating UI's `flip`/`shift`/`size`: opens it on the side you asked
for when it fits there, else on the opposite side when it fits there (the
root's position class is swapped, so `rinch-popover--top` is on a popover that
opened above, and its arrow points down); moves it back inside the viewport, 8px
from the edge, when it runs past the left or right edge (top or bottom, for a
`left`/`right` popover); and when it fits on neither side, puts it on the side
with more room with a `max-height` and `overflow-y: auto`. A dropdown that fits
is left exactly where its position puts it. The placement is written inline on
the dropdown element (`top`/`bottom`/`left`/`right`, its measured width as a
`max-width`, and the cap). Only what it writes is taken back at the next open, with your own
inline values (a `width`, `left`, `max-height` you set on `DropdownMenuDropdown`
/ `PopoverDropdown`) restored: the dropdown is measured as you styled it, a
`max-height` of yours still caps it (the cap written for a lack of room is never
above yours), and a `width` of yours still sizes it. It
follows the trigger while open (a scroll, an outer menu placing itself), and is
placed again when the window resizes or its content changes, narrowing with
content that gets narrower and widening back, up to the width it opened at,
when its content or the room it has there widens again. Only the viewport is a boundary, not a clipping ancestor.
`DropdownMenu`'s `left`/`right` positions have no stylesheet rules and are not
placed. A popover's offset is now a margin on the side facing its target rather
than a `translate`, so its `transform` is only the centring `translateX(-50%)`
(or none).

If you hand-roll a `position: fixed` overlay, offset it the same way
(`top: var(--rinch-window-top-inset, 0px)`); fixed resolves against the real
viewport, so a bare `top: 0` renders underneath the chrome. See
[Theming → Window Chrome Inset](./theming.md#window-chrome-inset).

**An overlay that animates must stay rendered.** Hide it with `visibility` or
`opacity` and animate `transform`; do not toggle `display`. An element that was
not being rendered has no before-change style, so un-hiding it and retargeting a
transitioned property in the same style pass animates nothing — on desktop *and*
in the browser, which refuses the same shape (that is what `@starting-style` and
`transition-behavior: allow-discrete` exist for). `Drawer` and `Popover` are the
two worked examples: both keep their panel rendered while closed, `Drawer` slides
its `transform` and `Popover` fades its `opacity`. See [the transitions section
of the rendering pipeline](../architecture/rendering-pipeline.md).

**To animate the close as well, delay the hide.** Put `transition: visibility 0s
linear <duration>` on the *hidden* state only: the box stays `visible` through
the transition's delay, then hides, and the shown state — which declares no
`visibility` transition — cancels a pending hide if the overlay reopens first.
`Drawer` and `Popover` both do this. `visibility` is transitionable on desktop
since issue #759, interpolated as CSS says (every step strictly inside a
transition with a `visible` end is `visible`), and unlike any other property
there its animated value reaches the descendants that inherit it, so the panel's
content stays on screen with it.

**Show the open state with `visibility: inherit`, not `visible`.** A declared
`visible` overrides an inherited `hidden`, so a panel shown that way paints
through a closed container around it — an open `Popover` inside a closed
`Drawer` did until issue #936. `inherit` is `visible` inside a visible
container and `hidden` inside a hidden one. `Popover`, `HoverCard` and
`LoadingOverlay` declare it. A panel nested in another overlay's panel then
takes that panel's *animated* value too: when both open in the same pass, the
inner one's own transition starts when the outer one's ends.

A `visibility: hidden` subtree is excluded from paint, from hit testing and from
the Tab order, which is most of what `display: none` was doing — but not all of
it, and the difference is that the box is still **there**. Two consequences to
know before you reach for it are below.

On desktop, "excluded from paint" covers the box's background, border and
shadow, and also its text, underline (wavy too) and line-through, `text-shadow`, inline
backgrounds, SVG shapes, scrollbar thumbs, `RenderSurface` frame, `filter`
overlay and read-only selection highlight (desktop drew the text until issue
#829), a hidden span on a line `text-overflow: ellipsis` cuts included
(#853). Two known exceptions remain: a hidden `data-viewport` still cuts its
hole in its ancestors' backgrounds (#854), and a ligature that straddles a
visibility boundary follows the wrong end of it (#852). As in CSS,
a descendant that declares `visibility: visible` is painted again.

A closed overlay costs paint nothing (#2137): a hidden subtree with no
`visibility: visible` descendant is skipped whole, by paint and by the stacking
sequence its positioned boxes would otherwise be hoisted into, so a page with a
closed `Drawer`, `Popover` or menu paints what the page without it paints. A
subtree that does hold a visible descendant is walked, for that descendant.


- **It still takes part in layout**, so a hidden overlay that is an in-flow
  child of an `overflow: auto` container contributes its box to that
  container's scrollable extent, and the container grows a scrollbar for
  content nobody can see — as it would in a browser. A `position: fixed`
  overlay (`Modal`, `Drawer`) is exempt, since #765: a fixed box is no part of
  any scroll range below the viewport.
- **A descendant may declare `visibility: visible`**, and it is shown again:
  paint draws it, the Tab order reaches it (`collect_focusable_nodes_from`
  tests each node on its own) and, since #843, hit testing hits it, as Chrome's
  `elementFromPoint` does. Before #843 hit testing rejected the whole subtree at
  the hidden ancestor, so such a node was painted and tabbable but not
  clickable.

Neither is a reason to go back to `display`, which cannot animate at all. They
are the two places to look when a closed overlay misbehaves.

```rust
// Modal
let modal_open = Signal::new(false);

Button { onclick: move || modal_open.set(true), "Open Modal" }

// The footer is pinned below the body: it stays in view while a tall body
// scrolls, and ends its buttons with a gap (`.rinch-modal__footer`).
let modal_footer: SectionRenderer = Rc::new(move |__scope| rsx! {
    Fragment {
        Button { variant: "outline", onclick: move || modal_open.set(false), "Cancel" }
        Button { onclick: move || modal_open.set(false), "Save" }
    }
});

Modal {
    opened_fn: move || modal_open.get(),
    onclose: move || modal_open.set(false),
    title: "Confirm Action",
    size: "md",
    footer: Some(modal_footer),

    Text { "Are you sure you want to proceed?" }
}

// Drawer
Drawer {
    opened: drawer_open.get(),
    onclose: move || drawer_close.set(false),
    title: "Settings",
    position: "right",  // left, right, top, bottom
    size: "sm",

    // Drawer content
}

// Notification
Notification {
    opened: show_notification.get(),
    title: "Success!",
    color: "green",
    position: "top-right",
    onclose: move || close_notification.set(false),
    "Your changes have been saved."
}

// Popover
Popover { position: "bottom",
    PopoverTarget {
        Button { "Click me" }
    }
    PopoverDropdown {
        Text { "Popover content!" }
        Button { size: "xs", "Action" }
    }
}

// DropdownMenu
DropdownMenu {
    DropdownMenuTarget {
        Button { "Menu" }
    }
    DropdownMenuDropdown {
        DropdownMenuLabel { "Application" }
        DropdownMenuItem { "Settings" }
        DropdownMenuItem { "Profile" }
        DropdownMenuDivider {}
        DropdownMenuItem { color: "red", "Delete" }
    }
}

// HoverCard
HoverCard { position: "bottom",
    HoverCardTarget {
        Text { weight: "bold", "@username" }
    }
    HoverCardDropdown {
        Group { gap: "sm",
            Avatar { name: "User Name" }
            Stack { gap: "xs",
                Text { weight: "bold", "User Name" }
                Text { size: "sm", color: "dimmed", "Bio here" }
            }
        }
    }
}

// LoadingOverlay — the `position: relative` on the container is REQUIRED.
// Without it the overlay's containing block is the nearest positioned ancestor
// further up — or the viewport, and it covers the whole window (the CSS rule,
// and what rinch-web has always done).
div { style: "position: relative; height: 200px;",
    // Your content
    LoadingOverlay { visible: is_loading.get() }
}
```

### Window Components

| Component | Description |
|-----------|-------------|
| `BorderlessWindow` | Container for borderless/transparent windows with custom titlebar |

```rust
use rinch::prelude::*;
use std::rc::Rc;

#[component]
fn app() -> NodeHandle {
    // For custom left section (e.g., menu button)
    let menu_open = Signal::new(false);
    let left_section: SectionRenderer = Rc::new(move |__scope| {
        rsx! {
            ActionIcon { onclick: move || menu_open.update(|v| *v = !*v),
                "☰"
            }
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

            // Your content here
            Stack { gap: "md",
                Title { order: 2, "Welcome!" }
                Text { "This is a borderless window." }
            }
        }
    }
}

fn main() {
    let window_props = WindowProps {
        title: "My App".into(),
        borderless: true,
        transparent: true,
        resize_inset: Some(8.0),
        ..Default::default()
    };

    App::new(app).window_props(window_props).run();
}
```

**BorderlessWindow Props:**

| Prop | Type | Description |
|------|------|-------------|
| `title` | `Option<String>` | Window title in titlebar |
| `radius` | `Option<String>` | Corner radius: none, xs, sm, md, lg, xl |
| `show_minimize` | `bool` | Show minimize button (default: true) |
| `show_maximize` | `bool` | Show maximize button (default: true) |
| `show_close` | `bool` | Show close button (default: true) |
| `left_section` | `Option<SectionRenderer>` | Custom content for titlebar left |
| `right_section` | `Option<SectionRenderer>` | Custom content before controls |
| `on_minimize` | `Option<Callback>` | Minimize callback |
| `on_maximize` | `Option<Callback>` | Maximize callback |
| `on_close` | `Option<Callback>` | Close callback |

The component provides:
- Rounded corners with configurable radius
- Draggable titlebar (via `app-region: drag`)
- Window control buttons with hover effects
- Left/right custom sections for menu buttons or additional controls
- Proper theming via CSS variables
- Window controls placed by the platform's convention (macOS on the left, the
  desktop's own layout on Linux, the right elsewhere), or by `controls_layout`
- A titlebar height you set with `titlebar_height` (default 36px)
- `--rinch-window-top-inset` published for overlays (the titlebar height, plus
  the menu bar height when one sits below it)

The titlebar is an in-flow element, so your content sits below it automatically.
A `position: fixed` overlay does not — it resolves against the real viewport and
would cover the titlebar and its close button. Offset such overlays by
`var(--rinch-window-top-inset, 0px)`; see
[Theming → Window Chrome Inset](./theming.md#window-chrome-inset).

### A transformed element contains its fixed descendants

A `position: fixed` element is placed against the viewport **unless** one of its
ancestors has a `transform` other than `none` (even `translateX(0)`), a
`filter` or `backdrop-filter`, a `perspective`, `contain: paint` or `layout`, or
a `will-change` naming one of those. That ancestor becomes its containing block:
the fixed element is placed against it, scrolls and is clipped with it, and is
painted under its transform. This is CSS (rinch matches Chrome here, and
`rinch-web` gets it from the browser).

It matters for overlays. The full-window dismiss backdrops of `Select`,
`DropdownMenu`, `Popover` and `ColorInput` are `position: fixed`; inside a
transformed element they cover only that element, and a tap outside it reaches
whatever is behind. So the built-in panels made to hold menus and forms carry no
transform when at rest: an open `Drawer` panel is `transform: none`, and a
centred `Popover` dropdown is centred by its placement, not by
`translate(-50%)`. `HoverCard`, `Tooltip` and `Notification` still centre with
`translate(-50%)`, so a menu inside one of those gets a backdrop the size of the
card; use a `Popover` for content that opens menus. Do the same in your own components: put a slide-in or a
centring transform on an element that does not hold menus, or remove it once the
animation ends.

## Building Custom Components

> **See the dedicated [Writing Components](./writing-components.md) guide** for the recommended approach using `#[component]` PascalCase functions. The manual `Component` trait approach below is only needed for advanced use cases.

## Building Custom Component Crates (Advanced)

You can create your own component library crate that integrates with Rinch's theme system.

### 1. Create the Crate

```toml
# Cargo.toml
[package]
name = "my-components"
version = "0.1.0"
edition = "2021"

[dependencies]
rinch-core = { path = "../rinch-core" }
```

### 2. Implement the Component Trait

Each component must implement the `Component` trait from `rinch-core`. Components receive a `RenderScope` for DOM construction and return a `NodeHandle`:

```rust
use rinch_core::{Component, NodeHandle, RenderScope};

/// A custom card component.
#[derive(Debug, Default)]
pub struct MyCard {
    /// Card title.
    pub title: Option<String>,
    /// Card variant.
    pub variant: Option<String>,
    /// Whether to show shadow.
    pub shadow: bool,
}

impl Component for MyCard {
    fn render(&self, scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        // Create the card element
        let card = scope.create_element("div");

        // Build CSS classes
        let mut classes = vec!["my-card".to_string()];

        if let Some(ref v) = self.variant {
            match v.as_str() {
                "elevated" => classes.push("my-card--elevated".to_string()),
                "outlined" => classes.push("my-card--outlined".to_string()),
                _ => {}
            }
        }

        if self.shadow {
            classes.push("my-card--shadow".to_string());
        }

        card.set_attribute("class", &classes.join(" "));

        // Add title if provided
        if let Some(ref title) = self.title {
            let title_div = scope.create_element("div");
            title_div.set_attribute("class", "my-card__title");
            title_div.set_text(title);
            card.append_child(&title_div);
        }

        // Append children
        for child in children {
            card.append_child(child);
        }

        card
    }
}
```

### 3. Add Event Handlers

For interactive components, add event listeners directly to DOM nodes:

```rust
use rinch_core::Callback;

pub struct MyButton {
    pub onclick: Option<Callback>,
}

impl Component for MyButton {
    fn render(&self, scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let button = scope.create_element("button");
        button.set_attribute("class", "my-button");

        // Add click handler if provided
        if let Some(ref cb) = self.onclick {
            let cb = cb.clone();
            button.add_event_listener("click", move |_| cb.invoke());
        }

        // Append children
        for child in children {
            button.append_child(child);
        }

        button
    }
}
```

`invoke` runs the app's handler untracked, so it is safe to call from inside one
of your component's effects too: whatever signals the handler reads, your effect
is not subscribed to them. See [Reactivity](reactivity.md#app-handlers-never-subscribe-the-effect-that-calls-them).

### 4. Create CSS Styles

Create a styles module that generates CSS for your components:

```rust
// src/styles/mod.rs
mod card;
mod button;

pub fn generate_all_styles() -> String {
    let mut css = String::new();
    css.push_str(&card::styles());
    css.push_str(&button::styles());
    css
}

// src/styles/card.rs
pub fn styles() -> String {
    r#"
.my-card {
    background: var(--rinch-color-body);
    border-radius: var(--rinch-radius-default);
    padding: var(--rinch-spacing-md);
}

.my-card--elevated {
    box-shadow: var(--rinch-shadow-md);
}

.my-card--outlined {
    border: 1px solid var(--rinch-color-border);
}

.my-card__title {
    font-size: var(--rinch-font-size-lg);
    font-weight: 600;
    margin-bottom: var(--rinch-spacing-sm);
}
"#.to_string()
}
```

### 5. Export Your Components

```rust
// src/lib.rs
pub mod styles;

mod card;
mod button;

pub use card::MyCard;
pub use button::MyButton;

// Re-export Component trait for convenience
pub use rinch_core::Component;

/// Generate all component CSS.
pub fn generate_css() -> String {
    styles::generate_all_styles()
}
```

### 6. Use Theme CSS Variables

Leverage Rinch's theme variables for consistency:

| Variable | Description |
|----------|-------------|
| `--rinch-primary-color` | Primary theme color |
| `--rinch-color-body` | Background color |
| `--rinch-color-text` | Text color |
| `--rinch-color-dimmed` | Dimmed/muted text |
| `--rinch-color-border` | Border color |
| `--rinch-color-{name}-{0-9}` | Color shades (e.g., `--rinch-color-blue-5`) |
| `--rinch-spacing-{xs,sm,md,lg,xl}` | Spacing scale |
| `--rinch-radius-{xs,sm,md,lg,xl}` | Border radius |
| `--rinch-radius-default` | Default radius |
| `--rinch-shadow-{xs,sm,md,lg,xl}` | Box shadows |
| `--rinch-font-size-{xs,sm,md,lg,xl}` | Font sizes |
| `--rinch-font-family` | Default font |
| `--rinch-font-family-monospace` | Monospace font |
| `--rinch-window-top-inset` | Height of the window chrome rinch draws above your content. Not theme-generated — published at runtime by the in-app menu bar / `BorderlessWindow` titlebar. A `position: fixed` overlay should offset by it (`top: var(--rinch-window-top-inset, 0px)`), since fixed resolves against the real viewport and would otherwise slide underneath the chrome. See [Theming](./theming.md#window-chrome-inset) |

### 7. Use Your Component Crate

```rust
use rinch::prelude::*;
use my_components::{MyCard, MyButton};

#[component]
fn app() -> NodeHandle {
    rsx! {
        MyCard { title: "Hello", variant: "elevated", shadow: true,
            Text { "Card content here" }
            MyButton { onclick: move || println!("Clicked!"),
                "Click Me"
            }
        }
    }
}

fn main() {
    let theme = ThemeProviderProps {
        primary_color: Some("blue".into()),
        ..Default::default()
    };
    App::new(app)
        .title("Custom Components")
        .size(800, 600)
        .theme(theme)
        .run();
}
```

## Component CSS Injection

Component CSS is automatically injected when you use `ThemeProvider`. To put it
in a cascade layer any app rule outranks, or to leave it out and style the
components yourself, set `ThemeProviderProps::component_styles`
(`ComponentStyles::Layered` / `Off`; see
[Layering and unstyled components](theming.md#layering-and-unstyled-components)).
If you need the CSS separately:

```rust
use rinch::components::generate_component_css;

let css = generate_component_css();
```

For custom component crates, inject your CSS alongside the theme:

```rust
use my_components::generate_css;

// Add to your HTML head or inject via ThemeProvider
let custom_css = generate_css();
```

## Replacing the built-in glyphs

The close X, the chevrons and the check that the components draw themselves
(not the ones they take as an icon prop) come from an `IconSet` you can provide
once, near the root:

```rust
use rinch::prelude::*;
use rinch_tabler_icons::TablerIcon;

create_context(
    IconSet::default()
        .close(IconSet::tabler(TablerIcon::SquareX))
        .chevron_down(IconSet::tabler(TablerIcon::CaretDown)),
);
```

| Slot | Drawn by |
|---|---|
| `close` | CloseButton (with no `icon`), Alert's close button, Modal, Drawer and Notification close buttons |
| `chevron_down` | Accordion's chevron |
| `chevron_left`, `chevron_right` | Pagination's previous/next; `chevron_right` also Tree's expander |
| `chevrons_left`, `chevrons_right` | Pagination's first/last |
| `check` | Stepper's completed step (with no `completed_icon`) |

A slot is any `Rc<dyn Fn(&mut RenderScope) -> NodeHandle>` (`SectionRenderer`);
`IconSet::tabler` draws a Tabler outline icon without its inline `1em` size so
the component's CSS sizes it. A replacement is drawn where the built-in `<svg>`
was: the component's CSS sizes an `svg` there (Accordion's replacement also
gets the `rinch-accordion__chevron` class the rotation targets, and CloseButton's
and Alert's get the `width`/`height` the built-in had), so draw an `<svg>` with
`stroke="currentColor"` to take the component's color. A slot left `None` keeps
the built-in glyph, and a component's own icon prop still wins over the set.
The set is read once, when a component renders (as the theme's other
component defaults are), and the glyph closure runs untracked: providing a
different set later changes the glyphs of components rendered after it, not
of those already on screen.

## Custom Components with #[component]

You can create reusable custom components using the `#[component]` macro. Components written in PascalCase become usable components in RSX:

```rust
use rinch::prelude::*;

#[component]
pub fn MyCard(
    title: String,
    color: String,
    children: &[NodeHandle],
) -> NodeHandle {
    rsx! {
        div { class: "my-card",
            h2 { {title.clone()} }
            div { class: "card-body", style: {move || format!("color: {}", color.clone())},
                children
            }
        }
    }
}

// Use in RSX:
#[component]
fn app() -> NodeHandle {
    rsx! {
        MyCard { title: "Hello", color: "blue",
            Text { "Card content here" }
        }
    }
}
```

**Key points:**
- **PascalCase** function names become components in RSX
- `children: &[NodeHandle]` is a special parameter that receives child content
- Use `children` in the body to render child elements
- `#[component]` auto-injects `__scope: &mut RenderScope` as the first parameter
- Props are regular Rust function parameters

**Without children:**
```rust
#[component]
pub fn StatusBadge(label: String, status: String) -> NodeHandle {
    rsx! {
        div { class: "badge",
            style: {move || format!("background: {}",
                if status == "success" { "green" } else { "red" })},
            {label.clone()}
        }
    }
}

// Use:
StatusBadge { label: "Active", status: "success" }
```

**With callback props:**

`Callback` and `InputCallback` have built-in defaults (no-op), so they work as direct props without `Option` wrapping:

```rust
#[component]
pub fn TodoItem(
    label: String,
    completed: bool,
    on_toggle: Callback,
    on_delete: Callback,
) -> NodeHandle {
    rsx! {
        Group { gap: "sm", align: "center",
            Checkbox {
                checked: completed,
                onchange: on_toggle,  // Forward directly — no Option unwrapping needed
            }
            Text { {label.clone()} }
            ActionIcon { variant: "subtle", color: "red",
                onclick: on_delete,
                "X"
            }
        }
    }
}

// Use — closures are auto-wrapped into Callback:
TodoItem {
    label: "Buy groceries",
    completed: false,
    on_toggle: move || toggle(id),
    on_delete: move || delete(id),
}
```

**Prop type defaults:**

The `#[component]` macro generates a `Default` impl for the component struct. Known types get sensible defaults automatically:

| Type | Default |
|------|---------|
| `String` | `String::new()` (empty) |
| `bool` | `false` |
| `Option<T>` | `None` |
| `Vec<T>` | `Vec::new()` |
| Numeric types | `0` / `0.0` |
| `Callback` | No-op (does nothing) |
| `InputCallback` | No-op (does nothing) |

Other types (e.g., custom structs) fall back to `Default::default()`, so they must implement `Default`.

## Icon System

Rinch provides a type-safe icon system built on [Tabler Icons](https://tabler.io/icons). Instead of passing arbitrary HTML strings, components accept `TablerIcon` enum values for discoverability and consistency.

`TablerIcon` lives in the `rinch-tabler-icons` crate and is **not** re-exported through the `rinch` prelude, so add it alongside `rinch`:

```toml
rinch-tabler-icons = { workspace = true }
```

> Older snippets may show a curated `Icon` enum from `rinch-core`. That enum no longer exists — every icon prop takes `Option<TablerIcon>`. A few names were spelled differently: `Icon::CheckCircle` is now `TablerIcon::CircleCheck`, and `Icon::XCircle` is `TablerIcon::CircleX`.

### Basic Usage

```rust
use rinch::prelude::*;
use rinch_tabler_icons::TablerIcon;

#[component]
fn app() -> NodeHandle {
    rsx! {
        Alert { icon: TablerIcon::InfoCircle, color: "blue", title: "Information",
            "This is an informational message."
        }

        Alert { icon: TablerIcon::CircleCheck, color: "green", title: "Success",
            "Operation completed successfully."
        }

        Alert { icon: TablerIcon::AlertTriangle, color: "yellow", title: "Warning",
            "Please review this carefully."
        }

        Alert { icon: TablerIcon::CircleX, color: "red", title: "Error",
            "Something went wrong."
        }
    }
}
```

### Available Icons

All 4,983 Tabler icons are available as enum variants — browse them at
[tabler.io/icons](https://tabler.io/icons), or iterate `ALL_ICONS` (with
`ICON_COUNT`) to build a picker. A sample of the common ones:

| Category | Icons |
|----------|-------|
| **Navigation** | `Home`, `ChevronUp`, `ChevronDown`, `ArrowLeft`, `ArrowRight`, `Menu2` |
| **Actions** | `Plus`, `Minus`, `X`, `Check`, `Search`, `Settings`, `Edit`, `Trash` |
| **Status/Alerts** | `InfoCircle`, `CircleCheck`, `AlertCircle`, `AlertTriangle`, `CircleX` |
| **Content** | `User`, `Mail`, `Phone`, `File`, `Folder`, `Photo`, `Copy` |
| **UI** | `Bell`, `Message`, `Send`, `Share`, `Download`, `Upload` |

Every icon has an Outline form; roughly a thousand also have real Filled
artwork, and asking for `TablerIconStyle::Filled` on one that doesn't falls back
to its outline paths. See [Icon System in CLAUDE.md](https://github.com/joeleaver/rinch/blob/main/CLAUDE.md#icon-system) for rendering icons standalone with `render_tabler_icon`.

### Components with Icon Support

Every prop below is `Option<TablerIcon>`; `rsx!` supplies the `Some(...)`, so
write `icon: TablerIcon::Check`, not `icon: Some(TablerIcon::Check)`.

| Component | Icon Props |
|--------|-----------|
| `ActionIcon` | `icon` |
| `Alert` | `icon` |
| `Notification` | `icon` |
| `AccordionControl` | `icon` |
| `Blockquote` | `icon` |
| `List` | `icon` |
| `ListItem` | `icon` |
| `Stepper` | `completed_icon`, `progress_icon` |
| `StepperStep` | `icon`, `completed_icon`, `progress_icon` |
| `NavLink` | `left_section`, `right_section`, `chevron_icon` |
| `Breadcrumbs` | `separator_icon` |
| `Pagination` | `first_icon`, `previous_icon`, `next_icon`, `last_icon` |
| `DropdownMenuItem` | `left_section`, `right_section` |
| `Tab` | `left_section`, `right_section` |

`Tree` takes its icons through data instead: `TreeNodeData::icon`, set with the
`with_icon(TablerIcon)` builder.

`List::icon` and the two `Stepper` icons are container **defaults** for the items
that set none — the item's own icon always wins — and were declared but wired to
nothing until #707. The container patches its items after they have rendered,
because a parent component renders after its children, and it patches whatever
lands beneath it afterwards too: an item a `for` reconcile appends, a
`show_dom` branch reveals, or a hand-rolled `append_child` adds takes the
default as it lands (issue #716). An item moved from one container into another
re-resolves against the one it now belongs to. `Stepper` goes one further and
re-derives when an item **leaves** as well (issue #745), because its answer is a
step's position: dropping a step, or moving one out, renumbers and restates every
step behind it.
`Stepper::progress_icon` stands in for the `progress_icon` a step did not set, so
it outranks that step's plain `icon`, exactly as the step's own `progress_icon`
would have.

### Examples

```rust
// NavLink with icons
NavLink {
    label: "Dashboard",
    left_section: TablerIcon::Settings,
    active: true
}

// Tab with icon
Tabs {
    TabsList {
        Tab { value: "home", left_section: TablerIcon::User, "Profile" }
        Tab { value: "settings", left_section: TablerIcon::Settings, "Settings" }
    }
}

// Dropdown menu items with icons
DropdownMenu {
    DropdownMenuTarget {
        Button { "Actions" }
    }
    DropdownMenuDropdown {
        DropdownMenuItem { left_section: TablerIcon::Edit, "Edit" }
        DropdownMenuItem { left_section: TablerIcon::Trash, color: "red", "Delete" }
    }
}

// Blockquote with quote icon
Blockquote { icon: TablerIcon::Quote, cite: "— Unknown",
    "The best code is no code at all."
}

// Stepper with custom icons. Each step's state comes from its position
// against `active`, so "Account" is completed and draws the CircleCheck,
// "Verify" is in progress and draws `2`, and "Complete" draws `3`.
Stepper { active: 1, completed_icon: TablerIcon::CircleCheck,
    StepperStep { label: "Account" }
    StepperStep { label: "Verify" }
    StepperStep { label: "Complete" }
}
```

### Benefits of the Icon System

1. **Type Safety**: Compiler catches typos and invalid icon names
2. **Discoverability**: IDE autocomplete shows all available icons
3. **Consistency**: All icons use the same SVG style and sizing
4. **Performance**: Icons render as structured nodes, enabling differential updates instead of full re-renders

## Reactive Component Props

Rinch supports two mechanisms for making component props reactive:

### 1. Reactive Closures on Any Prop (Re-renders Component)

Pass a closure `{|| expr}` to any component prop (like `variant`, `color`, `size`, `disabled`). When signals inside the closure change, the entire component re-renders with the new prop values:

```rust
let active = Signal::new(false);

rsx! {
    Button {
        variant: {|| if active.get() { "filled" } else { "light" }},
        color: {|| if active.get() { "green" } else { "gray" }},
        onclick: move || active.update(|v| *v = !*v),
        "Toggle me"
    }
}
```

This works on **all component props** — the macro detects closures and wraps the component in a reactive scope automatically.

### 2. `_fn` Props (Surgical DOM Updates)

For components that support `_fn` props, these provide more efficient updates that only touch the specific DOM node, without re-rendering the entire component. The `rsx!` macro auto-wraps `_fn` props — just pass a closure directly:

```rust
let is_checked = Signal::new(false);
let input_text = Signal::new(String::new());

rsx! {
    // Auto-wrapped: just pass a closure, no Rc::new() needed
    Checkbox {
        label: "Enable feature",
        checked_fn: move || is_checked.get(),
        onchange: move || is_checked.update(|v| *v = !*v),
    }

    TextInput {
        placeholder: "Type here...",
        value_fn: move || input_text.get(),
        oninput: move |value: String| input_text.set(value),
    }
}
```

### Reactive Props Summary

| Prop Type | Accepts `{|| ...}` | Update Strategy |
|---|---|---|
| HTML element attributes | Yes | Surgical DOM update |
| Component `style:`/`class:`, style shorthands, hyphenated attributes | Yes | Surgical DOM update (also on a component that re-renders for a struct prop) |
| Component `_fn` props | Yes (auto-wrapped) | Surgical DOM update |
| Component props (all others) | Yes | Full component re-render |

### Components with `_fn` Props

| Component | Reactive Prop | Purpose |
|--------|---------------|---------|
| `Checkbox` | `checked_fn` | Toggle checked class reactively |
| `Switch` | `checked_fn` | Toggle checked class reactively |
| `Radio` | `checked_fn` | Toggle checked class reactively |
| `TextInput` | `value_fn` | Reactive value binding |
| `NavLink` | `active_fn` | Toggle active class reactively |
| `NavLink` | `opened_fn` | Open/close nested links reactively (controlled) |
| `Progress` | `value_fn` | Update progress bar width reactively |
| `Modal` | `opened_fn` | Show/hide modal reactively |
| `Drawer` | `opened_fn` | Show/hide drawer reactively |
| `Notification` | `opened_fn` | Show/hide notification reactively |

### Controlled Input Pattern

For controlled inputs, use `value_fn` + `oninput` together. `value_fn` keeps the DOM in sync with your signal; `oninput` updates the signal from user input. Without `value_fn`, programmatic `signal.set("")` won't clear the input visually:

```rust
let text = Signal::new(String::new());

rsx! {
    TextInput {
        value_fn: move || text.get(),
        oninput: move |value: String| text.set(value),
        onsubmit: move || {
            println!("Submitted: {}", text.get());
            text.set(String::new());  // Clears the input thanks to value_fn
        },
    }
}
```

**The echo is not written back.** In this pattern every keystroke runs
`oninput` → signal → `value_fn`, which returns the very text the field already
shows. `TextInput`, `PasswordInput`, `Textarea` and `NumberInput` compare
`value_fn`'s result with the field's live text (`NodeHandle::live_value`,
issue #238) and write only when they differ — a normalising handler's rewrite,
or a programmatic change. The comparison is against the *live* text, not the
`value` attribute, which on the web still holds the last programmatic write
while the user types.

**Writing to the field the user is typing in.** A `value_fn` write (or any
`set_attribute("value")`) that lands on the *focused* field is adopted by the
field on both backends (issue #238): it becomes the text the next keystroke
edits, the caret keeps its logical position through the rewrite (a kept
prefix or suffix keeps the caret with it, a same-length rewrite such as a case
change leaves it in place, a resized rewrite puts it after the new text), a
selection survives, and the write is deferred while an IME composition is in
flight (applied when the composition ends). A programmatic write never
commits `onchange` by itself — only a user edit in the gesture does. So a
normalizing or rejecting `oninput` is safe to write back on every keystroke:

```rust
let digits = Signal::new(String::new());

rsx! {
    TextInput {
        value_fn: move || digits.get(),
        // Digits only: the rejected character never sticks, and the caret
        // stays put — on desktop as well as on the web.
        oninput: move |value: String| {
            digits.set(value.chars().filter(char::is_ascii_digit).collect())
        },
    }
}
```

Text inputs (`TextInput`, `Textarea`, `PasswordInput`, `NumberInput`) also
take an `onchange` prop — the commit boundary (issue #226): it fires once with
the final value when the typed gesture ends (focus leaves the control after a
modification, or Enter — blur-only for `Textarea`), and only if the user
modified it during the gesture — a programmatic write to a still-untouched
field moves the reference point with it, matching the browser's dirty flag. Keep `oninput` for the controlled-input signal
sync; use `onchange` for validate-on-commit and autosave-on-leave.

## Customization

Components automatically respond to theme settings:

```rust
let theme = ThemeProviderProps {
    primary_color: Some("violet".into()),  // All primary-colored components use violet
    default_radius: Some("lg".into()),     // Larger border radius everywhere
    dark_mode: true,                       // Dark theme colors
    ..Default::default()
};

// Components automatically adapt to the theme
App::new(app)
    .title("My App")
    .size(800, 600)
    .theme(theme)
    .run();
```
