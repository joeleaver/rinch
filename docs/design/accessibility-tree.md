# An accessibility tree for the desktop (#2737)

**Status:** design; implemented in the PR stack that follows it.
**Context:** on the desktop, rinch's `a11y` feature gives assistive
technology (AT) one thing: the rich-text editor's model, derived by
`rinch_editor_core::a11y::build_tree_update` and pushed through
`accesskit_unix` by `crates/rinch/src/editor/a11y.rs` while an editor has the
keyboard. Nothing derives a tree from the DOM. A `button`, a heading, a text
`input`, a list: none reaches AccessKit, and the ARIA the components write
(`aria-label`, `aria-expanded`, `aria-selected`, `role`) is stored and never
read. A screen reader on Linux sees an empty window. deskrinch (a panel and
launcher, the issue's reporter) and rinchmon (whose custom-cards edit mode
announces each move) both need ordinary elements to be accessible.

The web backend needs none of this: `rinch-web` renders the browser's own
DOM, and the browser builds the platform tree from the same tags and ARIA
(section 6).

## 0. Goals and limits

- **One AccessKit tree per window**, derived from its document: roles from
  tags and `role`, names, descriptions, states, bounds, focus, actions, live
  regions. Several windows in one process (#2416) each have their own.
- **The ARIA the components already write feeds it.** An app written for the
  web build is as accessible on the desktop, and components change only where
  they lack ARIA a browser would also need.
- **Incremental.** A frame that changed three attributes sends three nodes, not
  the tree.
- **Free when no AT is attached.** No derivation, no recording, no allocation
  and no perf counter moves until AccessKit activates the window; the
  `perf_*` baselines (which run without the feature, and with it inactive)
  stay exact.
- **The editor's tree is kept**, merged into the window's tree at the
  editor's container rather than replaced.
- AccessKit **0.24** and `accesskit_unix` **0.22**, the versions rinch already
  uses (recorded in `docs/internals/dependencies.md` with the implementation).
  `accesskit_consumer` 0.37 (already in the lock file, under `accesskit_unix`)
  is the test oracle.

Not in this design: the Windows and macOS adapters (the bridge stays a no-op
there, as today; their hand-written adapters are #2737's follow-up, since the
published `accesskit_winit` binds winit 0.30), and text-field caret and
selection exposure (section 4.4).

## 1. Where the code lives

| Piece | Crate | Why there |
|---|---|---|
| Change recorder | `rinch-dom` (`a11y_changes.rs`), no AccessKit types | The mutations happen there; an `Option` that is `None` until activation |
| DOM → AccessKit derivation, incremental state, action targets | new crate **`rinch-a11y`** (depends on `rinch-dom`, `accesskit`) | Pure: document in, `TreeUpdate` out. Its tests run in every `cargo test --workspace` (a feature of `rinch-dom` would leave them unrun: nothing in the workspace turns `a11y` on) |
| Adapter, activation, actions, the editors' content | `rinch` (`a11y/` module, `a11y` feature) | The platform and the event loop are the shell's |

`rinch-a11y` is a dependency of `rinch` only under `a11y`, so an app without
the feature compiles none of it.

## 2. Mapping the DOM

### 2.1 Nodes and ids

Every DOM node that can carry meaning gets one AccessKit node, and the tree
keeps the DOM's shape: an element's AccessKit children are its DOM children
in order, so a structural change re-sends one parent. Ids are
`NodeId(raw_id + 1)`, the window root is `NodeId(0)`:

- the document node is the root, `Role::Window`, labelled with the window's
  title (the shell hands it over);
- an element maps by section 2.2. A plain `div`/`span`, and `html`/`body`,
  are `Role::GenericContainer`, which AccessKit's platform filter makes
  transparent, so the tree carries no wrapper noise;
- a text node is `Role::Label` with its text, white space collapsed, as its
  value (`label_comes_from_value`), which is how AccessKit models static text.
  A white-space-only text node is emitted hidden, so a text write that makes
  it visible re-sends that node and not its parent;
- comments, `<script>`, `<style>`, `<head>` and its children are not emitted
  (never in a parent's child list);
- **hidden:** `display: none` (on the node or an ancestor), the `hidden`
  attribute and `aria-hidden="true"` set `hidden` on the node. `visibility:
  hidden` does not (#3671): a descendant can be `visible` again, and Chrome
  exposes it, so the invisible element is sent as a nameless
  `GenericContainer` with its own text hidden. AccessKit excludes a hidden node's subtree, as a browser does, and the
  child lists do not depend on style, so a class toggle that hides a dialog
  re-sends one node.

Slab ids are reused, so the state keeps, for each emitted node, the child list
it last sent: a parent's new list is compared with its old one, the subtrees
that left are forgotten first (for every parent in the batch), and the ones
that arrived are emitted whole afterwards. Forgetting before emitting is what
makes an id freed and reused in one frame come out right.

### 2.2 Roles

An explicit `role` wins when it names an ARIA role AccessKit has (the first
recognised token of the list, as ARIA says); `presentation`/`none` map to
`GenericContainer`. Otherwise the tag decides:

| Tag | Role | Tag | Role |
|---|---|---|---|
| `button`, `input type=button/submit/reset` | `Button` | `a[href]` | `Link` |
| `input type=checkbox` | `CheckBox` (`Switch` with `role=switch`) | `input type=radio` | `RadioButton` |
| `input` text-like (`text`, none, unknown) | `TextInput` | `input type=search/email/tel/url/password/number` | `SearchInput`, `EmailInput`, `PhoneNumberInput`, `UrlInput`, `PasswordInput`, `SpinButton` |
| `input type=range` | `Slider` | `textarea` | `MultilineTextInput` |
| `select` | `ComboBox` (`ListBox` with `multiple` or `size > 1`) | `option` | `ListBoxOption` |
| `h1`–`h6` | `Heading`, level 1–6 | `p` | `Paragraph` |
| `ul`, `ol`, `menu` | `List` | `li` | `ListItem` |
| `img`, `svg` with a name (an svg's children are never emitted) | `Image` | `table`, `tr`, `td`, `th` | `Table`, `Row`, `Cell`, `ColumnHeader` |
| `nav`, `main`, `header`, `footer`, `aside`, `section[aria-label]`, `form`, `search` | the landmark roles | `dialog` | `Dialog` |
| `label` | `GenericContainer` (it names its control, 2.3) | `hr` | `Splitter` |
| `progress`, `meter` | `ProgressIndicator`, `Meter` | `blockquote`, `code`, `pre` | `Blockquote`, `Code`, `GenericContainer` |

rinch's own markers count as their HTML twins: `data-disabled` as `disabled`
(`rinch_dom::node::node_is_disabled`, the rule focus and `:disabled` share),
an element with a live `data-rid` and no other role is exposed with the
`Click` action (4.2) but keeps its role, as Chrome keeps a `div` with a click
listener generic.

### 2.3 Names and descriptions

The name, first that answers (the accname order, cut to what rinch has):

1. `aria-labelledby`: the text of each referenced element, joined by spaces;
2. `aria-label`, when not blank;
3. for a form control, its labels: a `<label for=id>` and an enclosing
   `<label>` (the same rule as `label_activation.rs`, moved to `rinch-dom` so
   both read one), their text without the control's own;
4. `alt` for an `img` (and `input type=image`);
5. **from contents** for the roles whose name is their text: button, link,
   checkbox, radio, switch, tab, option, menu items, tree item, heading, cell,
   column header, tooltip: the text of the subtree, hidden nodes skipped;
6. `title`, then `placeholder` for a text field.

The description is `aria-describedby`'s text, else `title` when the name did
not use it. Names are computed into `label` strings; `labelled_by` is not set
(AccessKit's consumer unwraps each `labelled_by` target, so a dangling id
would panic it). The text of a subtree is its non-hidden text nodes, white space
collapsed, plus the `alt` of its images and the name of nested controls.

A name reads other nodes, so it has **dependencies**: a node's derivation
records every node whose subtree it read (its own, for name-from-contents;
each label; each referenced element) and every id it looked up. When a node
changes (its attributes or text, its child list, or its hidden state), its
ancestors are walked (depth, not size), and each dependent of an ancestor is
re-derived. A change to an `id` re-derives the nodes watching the old and the
new value, and so does a subtree that arrives or leaves carrying ids (an `if`
dropping `<span id=lbl>` writes no `id` attribute): the forget and emit steps
of 2.1 report the ids they pass. So a button's label text edited three levels down
renames the button, and an `aria-labelledby` target created after its
referrer names it when it arrives.

### 2.4 States and values

| Source | AccessKit |
|---|---|
| `checked` (checkbox, radio), `aria-checked` `true`/`false`/`mixed` | `toggled` |
| `aria-pressed` (makes a `Button` a toggle button) | `toggled` |
| `aria-expanded` | `expanded` |
| `aria-selected`; an `<option>`'s selectedness | `selected` |
| `disabled`/`data-disabled` (`node_is_disabled`), `aria-disabled="true"` | `disabled` |
| `readonly`, `aria-readonly` | `read_only` |
| `required`, `aria-required` | `required` |
| `aria-invalid` | `invalid` |
| a text field's value (`rinch_dom::form_control::control_value`; a password field's masked) | `value` |
| `placeholder` | `placeholder` |
| `aria-valuenow`/`min`/`max`, a range input's `value`/`min`/`max`/`step` | `numeric_value`, `min_numeric_value`, `max_numeric_value`, `numeric_value_step` |
| `aria-valuetext` | `value` |
| `aria-level`, `h1`–`h6` | `level` |
| `aria-haspopup`, `aria-modal`, `aria-orientation`, `aria-controls`, `aria-activedescendant` | `has_popup`, `modal`, `orientation`, `controls`, `active_descendant` |
| the element's painted border box (`rinch_dom::paint::painted_border_box`) | `bounds`, logical px; the root's `transform` scales by the window's scale factor |

A text field's live value is its `value` attribute, so a keystroke is one
attribute write and re-sends one node.

## 3. Incremental updates

### 3.1 Recording

`NodeTree` gains `a11y_changes: Option<Box<A11yChanges>>`, `None` until the
shell activates the window. The document's mutation entry points
(`set_attribute`, `remove_attribute`, `set_text_content`, the tree operations,
`set_inner_html`/`parse_html`, `clear_children`, `remove_subtree`) call one
`#[inline]` `note_*` that tests the `Option` and returns: one predictable
branch, no counter, no allocation. Active, it records

- `attrs`: nodes whose attributes or text changed;
- `children`: parents whose child list changed;

A node whose `id` or `for` changed is among `attrs`, and the tree re-indexes
those before it derives anything, so a name that moves with an id needs no
flag of its own. Which boxes a frame restyled or moved is not recorded
either: the damage path already lists them for the paint
(`paint_dirty_nodes`, and `note_full_restyle` for a whole-document restyle),
and `NodeTree::take_a11y_moves` hands the tree what was pushed there since it
last looked; the recorder keeps what a paint drained in between (#3672).
The hidden and bounds walk (3.2) starts at those nodes. A slab id carries its
slot's generation, so an id freed and its slot reused is a different id and
needs no record of creations.

Attribute writes the shell makes for its own bookkeeping (`data-hovered`,
`data-focused`, …) are recorded too, cheaply; the derivation finds the node
unchanged and sends nothing (3.2).

### 3.2 Syncing

Once per turn, after layout (where `sync_a11y` sits today), the shell calls
`A11yTree::update(&doc, focus) -> Option<TreeUpdate>`:

1. take the recorder's sets (leaving it empty and allocated);
2. from each node the damage path marked since the last turn, compare
   `hidden` and `bounds` with what was last sent: changed nodes join `attrs`.
   The walk goes on into a node's children only when what it hands them (its
   painted origin, composed transform and scroll offset) changed since the
   walk last looked, into its inline content always, and into a subtree that
   showed again whole. A scroll visits the scroller's content, a restyle the
   restyled box; only a whole-document restyle walks every node (#3672).
   Each place and hidden ancestor is read from its parent's answer, kept for
   the turn, so the walk and the derivations cost one step per node they
   reach, not one per ancestor of each (#3693);
3. extend `attrs` by the dependents of `attrs`, `children` and the hidden
   flips (2.3);
4. re-derive `children` parents (forget, then emit, 2.1), then each `attrs`
   node; a derived node equal to the one last sent is dropped (`accesskit::Node`
   is `PartialEq`), so a hover's attribute write sends nothing;
5. `focus` (from the shell's focus arbiter, 4.1) and the window title complete
   the update; `None` when nothing changed and focus did not move.

**Only emitted ids are ever sent.** The consumer panics on an update naming
a node it does not have (a focus, a child, a node no parent reaches). So the
tree keeps the set of ids it has emitted, reachable from the root, and every
update is checked against it: a recorded node the tree never emitted (under
an editor's container, under `<head>`) is skipped in step 4; editor nodes are
held until their container is emitted (5); the focus maps to the nearest
emitted ancestor-or-self of the focused node (4.1).

The first update after activation is the full tree (`tree: Some`), built by
the same derivation from the root.

### 3.3 Activation

AccessKit's activation is the gate. Each `ShellWindow` makes its bridge when
its OS window is made. The adapter's `ActivationHandler` runs on the
adapter's thread: it sets a shared `needs_full` flag, returns `None`
(AccessKit then waits for the first `update_if_active`, and its first tree
must be a full one) and sends `A11yActivate` to that window
(`EventFor::Sender(Some(doc_key))`). The update is built **inside** the
`update_if_active` closure, which the adapter runs under the lock its
activation takes: the closure reads `needs_full` there and builds the full
tree when it is set, so an AT that deactivates and re-activates before the
main thread hears of it still gets a full tree first (an increment into a
`Pending` adapter panics in `accesskit_consumer::Tree::new`). On the main thread the window installs the
recorder and an `A11yTree`, and the next sync sends the full tree.
`DeactivationHandler` sends `A11yDeactivate`: both are dropped, and the window
is back to costing nothing. Between activation and deactivation the cost is
what 3.2 says.

## 4. Focus and actions

### 4.1 Focus

The update's `focus` is the node the focus arbiter gives the keyboard:
`FocusTarget::Node`/`Input`/`Select` map to their element, `Editor(c)` to the
editor's root node at `c` (section 5), a surface to its element, nothing to the root;
then to its nearest emitted ancestor-or-self (3.2), so a `<button>` drawn in an
editor embed, whose DOM is not emitted, gives the focus to the editor. A focus move is one update with
no nodes. Window focus is the adapter's `update_window_focus_state`, as today.
Every element the focus rule counts focusable gets `Action::Focus`; that rule
is the shell's (`app/focusability.rs`), so the shell hands the derivation a
predicate rather than `rinch-a11y` keeping a second copy.


### 4.2 Actions

An `ActionRequest` arrives on the adapter thread and is sent to its window as
`A11yAction`. On the main thread `rinch-a11y` maps its target back to a DOM
node (only ids it emitted; anything else is dropped) and the shell applies:

| Action | What rinch does |
|---|---|
| `Focus` | the script focus path, `focus_element_with_ring(node, true)` |
| `Click` | focus it if focusable, then `activate_focused_node`: the nearest live `data-rid`, as Enter on a focused node; a `<select>` opens; a `<label>`'s control is clicked |
| `Increment` / `Decrement` | focus, then a synthetic `ArrowUp` / `ArrowDown` key press through the ordinary key path, so a component's own `onkeydown` (a `Slider`'s, #2185) steps it as a keyboard user would, and a native range or number `<input>` steps by its default action, as Chrome's (#3714) |
| `SetValue` (text field) | focus, select all, then the text-input path (`handle_text_input`, or a delete for `""`): `oninput` fires, undo records it, as typing does; then `onchange` (a commit), as Chrome fires input and change (#3714) |
| `SetValue` (range `<input>`) | the value sanitized onto the input's range and step, then `oninput` and `onchange` if it changed, with no focus move, as Chrome's slider (#3714) |
| `ScrollIntoView` | `request_scroll_into_view` |
| `SetTextSelection` in an editor's tree | that editor's selection, as today, for any editor, not only the focused one |

`Click` goes to elements (and text) with a live `data-rid` in their ancestor
chain and no disabled element between, as Chrome's "click ancestor" does, and to
buttons, links, checkboxes, radios, options and `<select>`s; `Increment` and
`Decrement` to sliders and spin buttons that take focus (a read-only number
input excepted); `SetValue` to text fields that are neither disabled nor
read-only, and to range inputs.

### 4.3 Live regions

`aria-live="polite"`/`"assertive"` (`"off"` clears it), and the implicit
regions `role=status`/`log` (polite) and `alert` (assertive), set `live` on
the region's node, and `aria-atomic`, `live_atomic`. A live region with no
role of its own (a bare `<div aria-live>`) is `Role::Section`, not
`GenericContainer`: AT-SPI's adapter drops the change events of nodes its
filter excludes, and it excludes `GenericContainer`, so a generic region would
never be announced. AT-SPI announces a live
node when it is added with a name and whenever its **name** changes
(`accesskit_atspi_common`, `notify_property_changes`), so a region's name is
its text (2.3, from contents) unless `aria-label` or `aria-labelledby` names
it (a `title` is then its description), and the dependency walk re-derives it when any
text inside it changes. rinchmon writing "Moved CPU card to position 3" into a
`role=status` element is one text write, one re-derived region, one
announcement. The whole region's text is announced, which is
`aria-atomic="true"`'s behaviour; announcing only the changed part, as
`aria-atomic="false"` asks, needs an announcement API AccessKit 0.24 lacks.

### 4.4 Text fields

A text field exposes its value, placeholder and states. Its caret and selection
(AccessKit `TextRun` children with character lengths, as the editor's tree
has) are a follow-up: the field's text layout is the form-control path's, and
exposing it means a run per line kept in step with editing.

## 5. The editor

The editor's derivation (`rinch_editor_core::a11y`) stays as it is. Its nodes
are **merged into the window's tree**, in one id space, rather than pushed as
an AccessKit subtree: AccessKit 0.24's grafts would work, but each graft is an
ordering contract (the graft before its subtree, no focus on a graft whose
subtree is missing, no subtree for a graft that left; the consumer panics on
each), kept across activations, and the merge has none.

- **Ids.** An editor node's local id (a document position, or a text run's
  `TEXT_RUN_BIT | position`) is re-encoded as `EDITOR_SPACE | editor << 40
  | run << 39 | position`, which no DOM id reaches (`EDITOR_SPACE` is bit 63;
  a DOM id, generation included, is under 2^53). `editor` is the number this
  `A11yTree` gave the editor when it first received it, not the container's
  id, which no longer fits once its generation is counted. A position past
  its field is refused, and that editor exposed as its DOM instead. The
  editor's own root id maps to the container's. The remap rewrites the ids an
  editor node holds: its children and its root's text selection.
- **Shape.** The container element's node *is* the editor's root (its role,
  children and selection), so the rendered DOM under it is not exposed
  twice, and its DOM children are never emitted.
- **Updates.** Each turn, for every editor registered in the document (a new
  registry query, `rinch_editor_view::editors_in_doc`) whose `(doc,
  selection)` moved since this `A11yTree` last received it (a new tree, after
  activation, has received none), the shell hands `A11yTree` the editor's new
  nodes. They are held for the container and sent only while the container is
  emitted: an editor nested in another's embed, or one whose container was
  `remove`d but is still registered, sends nothing. The
  tree diffs them against what it last sent for that container (dropping
  equal nodes, forgetting nodes that left) and sends the rest **in the same
  `TreeUpdate`** as the DOM's changes. A container that leaves the document
  takes its editor's nodes with it, as any subtree does.
- **Activation.** The full tree is built from the DOM and the editors'
  latest nodes the tree holds, so re-activation needs no replay.
- **Actions** whose target is in an editor's space (`SetTextSelection`) are
  decoded back to the editor's local ids and applied to that editor, focused
  or not. The old bridge (`editor/a11y.rs`,
pushed only for the focused editor, on the main window only, and holding a
snapshot even with no AT) is replaced by the per-window bridge.

## 6. The web backend

Nothing to build: the browser derives the platform tree from the real DOM,
and ARIA and live regions work natively. What this design adds to the
components (`role="switch"` on `Switch`'s input, ARIA where a component had
none) is written through the same attributes on both backends, so both get
it. A desktop-only marker (`data-disabled`) has no meaning to a browser's AT,
which is why the components write `disabled`.

## 7. Testing without a screen reader

- **`rinch-a11y`'s tests** build a `RinchDocument` from HTML, activate the
  recorder, and feed every `TreeUpdate` into `accesskit_consumer::Tree`, the
  model the platform adapters themselves read, then assert through it: roles,
  `label()` (which follows `labelled_by`), states, focus, the filtered
  children a screen reader sees. Every incremental update is also checked
  against a full rebuild of the same document (the two trees must agree), so
  an increment that forgets a node fails.
- **Cost:** a test asserts the recorder is `None` and that a document mutated
  with no AT allocates nothing for it; the exact perf baselines run without
  activation and must not move.
- **Increment size:** tests pin how many nodes an attribute write, a text
  edit and a structural change send.
- **Live regions:** the AT-SPI announcement itself is asserted through
  `accesskit_atspi_common`'s adapter with a recording callback (no D-Bus):
  a text write into a `role=status` region emits one `Announcement` with the
  new text.
- **Actions:** shell tests (`TestApp`) send `ActionRequest`s and check the
  focus moved, the handler ran, the value changed and `oninput` fired.

## 8. The PR stack

1. This note.
2. The recorder and `rinch-a11y` (roles, names, states, bounds, hidden,
   incremental, focus mapping, the editors merged in), tested through
   `accesskit_consumer`.
3. The per-window bridge in `rinch`: activation, focus from the arbiter, the
   editors handed over.
4. Actions and live regions.
