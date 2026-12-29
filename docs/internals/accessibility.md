# Accessibility: the window's AccessKit tree

Read this page when your task touches: `rinch-a11y`, the accessibility change
recorder in `rinch-dom` (`NodeTree::a11y_changes`), roles, names and states a
screen reader hears, or the editor's AccessKit nodes in a window's tree.

The design is `docs/design/accessibility-tree.md` (#2737). This page says how
the code does it, and where it differs from the design.

## Where it lives

| Piece | File |
|---|---|
| Change recorder (no AccessKit types) | `crates/rinch-dom/src/node/tree/a11y_changes.rs` |
| Ids | `crates/rinch-a11y/src/ids.rs` |
| Roles, what is emitted | `crates/rinch-a11y/src/role.rs` |
| Names and descriptions (accname order) | `crates/rinch-a11y/src/name.rs`, text gathering in `text.rs` |
| States and values | `crates/rinch-a11y/src/states.rs` |
| Disabled, through ancestors | `crates/rinch-a11y/src/disabled.rs` |
| Live regions | `crates/rinch-a11y/src/live.rs` |
| The actions a node offers | `crates/rinch-a11y/src/actions.rs` |
| Carrying actions out | `crates/rinch/src/shell/rinch_runtime/a11y_events.rs`, `crates/rinch/src/app/a11y_actions.rs` |
| One node's derivation, the id index, bounds | `crates/rinch-a11y/src/derive.rs` |
| The incremental tree (`A11yTree`) | `crates/rinch-a11y/src/tree.rs` |
| Editors merged in | `crates/rinch-a11y/src/editor.rs` |
| Tests (through `accesskit_consumer`) | `crates/rinch-a11y/tests/it/` |

## The recorder

`NodeTree::a11y_changes` is `None` until `enable_a11y_changes()`. The mutation
entry points call `note_a11y_attrs` (attribute or text written) and
`note_a11y_children` (a child list changed): `#[inline]`, a test of the
`Option` and a return. No counter moves and nothing allocates while it is off,
so the perf baselines do not move; `with_no_assistive_technology_the_recorder_is_off_and_records_nothing`
pins that it stays `None`. Call sites: `dom_impl/content.rs` (attributes, text,
a textarea's value), `dom_impl/tree.rs` (append, insert, replace),
`dom_impl/clear_children.rs` and `style_resolution/child_list_invalidation.rs`
(removal), and the style pass's generated boxes, which it inserts and frees
itself (`style_resolution/pseudo.rs`, `list_markers.rs`). A new mutation entry point that changes attributes, text or a child
list must call one of them, or a screen reader goes on hearing the old tree;
the harness's full-rebuild comparison (below) catches a missed one in any test
that exercises it.

Two things the design recorded are not recorded:

- **Restyles and moved boxes.** The damage path already lists them: every
  layout that moves or resizes a box, restyle, animation tick, scroll and
  attribute write pushes the node onto `damage.paint_dirty_nodes` for the
  paint, and a whole-document restyle (theme, stylesheet, viewport media flip)
  calls `note_full_restyle`. `NodeTree::take_a11y_moves` hands `A11yTree` the
  entries pushed since it last took them (#3672). The paint drains that list
  on its own schedule, so the recorder keeps a watermark into it, and
  `consume_paint_dirty` copies the entries past it into the recorder before
  draining (`note_a11y_paint_consumed`, one branch while off);
  `note_full_restyle` sets the recorder's `everything`.
  The hidden/bounds walk (`rinch-a11y/src/tree/moved.rs`) starts at those
  nodes, not at the root. Each sent element keeps the `Frame` it handed its
  children when the walk last looked (painted origin, composed transform,
  scroll offset); the walk goes into a node's children only when that frame
  changed, and otherwise only into its inline content (`ifc_root` set), which
  a re-laid-out root places without pushing. An anonymous block box, in no
  node's `children`, stands for its run's members. A node shown again has its
  whole subtree walked, since roots under a hidden node are dropped. Text
  nodes are not visited (they carry no bounds). `everything` walks the whole
  tree. The `a11y_bounds_visits` counter counts the nodes visited;
  `crates/rinch-a11y/tests/it/moved.rs` pins it: a scroll visits the
  scroller and its rows (31 of a 105-node page that the old
  generation-gated walk visited whole on every such turn), a restyle of one
  box visits 1.
- **Places and hidden ancestors, once per turn.** A node's painted box comes
  from every box-tree ancestor's origin, transform and scroll, and whether it
  is under a hidden subtree from every element ancestor's `hidden`. Asked one
  node at a time (`painted_border_box`, an ancestor loop), each answer walks
  to the root, so a turn that walked and derived N nodes D deep took N·D
  steps. `Placement` (`rinch-a11y/src/place.rs`, #3693) keeps each
  ancestor's answer for the turn instead: boxes and frames through
  `rinch_dom::paint::PositionCache`, which places each node once from its
  box-tree parent's place (top-down, as the transformed path of
  `compute_absolute_position_and_transform` does), and hidden ancestors in
  a map by node. The walk, every derivation and the full build read all
  their boxes from it, so bounds compared with bounds were summed the same
  way (the cache's top-down sum can differ from the untransformed fast
  path's bottom-up one in the last bits). It is emptied at the end of each
  update. `a11y_ancestor_steps` counts its answers;
  `crates/rinch-a11y/tests/it/ancestor_steps.rs` pins it: moving 20 rows
  under 30 divs takes 86 steps (5,456 before), building that tree 88
  (3,621 before).
- **Created nodes and `id` writes.** A raw id carries its slot's generation, so
  a reused slot is a new AccessKit id. A node whose `id` or `for` changed is in
  `attrs`; the tree re-indexes those before deriving.

## Ids

The document node is `ROOT` (`NodeId(0)`), any other DOM node `raw + 1`. An
editor's nodes are `1 << 63 | editor << 40 | run << 39 | position`, where
`editor` is the number this `A11yTree` gave the editor on first receiving it
(the container's raw id, generation included, does not fit 23 bits). The
editor's own root id maps to its container's id. `A11yTree::editor_target`
turns an AccessKit id back into `(container, the editor's local id)`, for
actions and text selections; `dom_target` does the same for DOM nodes the tree
emitted.

## The tree

`A11yTree::update(&mut NodeTree, focus)` returns the full tree on its first
call and an increment (or `None`) after. It keeps every node it sent with its
child list, the nodes and ids its name or state read (`Deps`), and reverse
watch maps, so a write to a label's text re-derives the control it names.
Child lists are diffed: the subtrees that left every changed parent are
forgotten first, then the arrivals emitted, which is what makes ids reused in
one frame come out right. A derived node equal to the one last sent is not
sent. Only emitted ids are ever sent: the consumer panics on an update naming
a node it does not have.

What is emitted: every element and text node except comments and the
document's metadata (`head`, `script`, `style`, `template`, …). CSS-generated
boxes are emitted, as a browser exposes generated content; rinch's
`rinch-marker` box (a list item's `::marker`) is `Role::ListMarker`. Plain
containers are `GenericContainer`, which AccessKit's filter makes transparent. A
`<textarea>`'s text children are its value and are not emitted (it records
itself as a dependency, so a write to one re-derives it), nor are an editor
container's, nor an `<svg>`'s: an unlabelled svg is presentational and a
labelled one an `Image`, whose children ARIA makes presentational (#3671),
so an icon's `<text>` never reaches a name or the tree.

**Hidden and invisible.** `text::is_hidden` (`hidden`, `aria-hidden="true"`,
`display: none`) sets `hidden`, and AccessKit drops the whole subtree.
`visibility: hidden`/`collapse` is different, because a descendant with
`visibility: visible` paints again and Chrome exposes it: an invisible
element (`text::is_invisible`) is sent as a bare `GenericContainer` (no name,
states or actions; `derive::invisible_node`), its text children are hidden,
and its other children are derived as usual, so a visible one is reachable.
Names skip invisible text the same way (`text::collect`). The walk
(`tree/moved.rs`) compares each element's invisibility with what was last
derived (`Sent::invisible`); a flip re-derives the element and its text, and
walks its subtree whole, since descendants inherit the value.

**Attribute dependencies.** Besides subtrees and ids, a derivation can read
another element's own attributes (`Deps::attrs`, watched in `watch_attrs`):
a `header`'s or `footer`'s ancestors, whose role takes the landmark away. A
write to one of them re-derives the header, not everything under it.

**Landmark scoping and regions** (`role.rs`, #3715, measured in Chrome 159).
A `header` is `Banner` and a `footer` `ContentInfo` unless an ancestor's
*role* is `article`, `complementary`, `main` or `navigation` (written or
implicit), or the ancestor is a `<section>` with no role of its own. Its role
counts, not its tag: `<section role="none">` and `<nav role="button">` take
nothing. A `region` takes nothing either, though HTML-AAM lists it: in Chrome
a header inside a named `<div role="region">` or `<section role="region">` is
still the page's banner. A `region` is one only with a name
(`region_is_named`): an `aria-label` with more than white space, any `title`
attribute (even empty), or an `aria-labelledby` naming an element that exists
(even an empty or hidden one). Without one, a `role="region"` token is passed
over for the next token or the element's own role (`<div role="region">` is a
`GenericContainer`, `<section role="region">` a plain section, which scopes a
header), and a `<section>` is a `GenericContainer`. The ids looked up are the
reader's `Deps::ids`, so a label target that arrives later makes the region
one and re-derives a header under it. Chrome's own `sectionheader` and
`sectionfooter` roles are rinch's `GenericContainer`.

**Presentational roles** (`role.rs` `explicit_role`, #3763, measured in
Chrome 159). A first known token `none` or `presentation` is ignored when
the element is focusable (`effective_tabindex`, and not a natively disabled
control, which takes no focus) or carries one of Chrome's conflicting
global attributes, by presence whatever the value (`CONFLICTING_GLOBALS`:
`aria-atomic`, `-braillelabel`, `-brailleroledescription`, `-busy`,
`-controls`, `-current`, `-describedby`, `-description`, `-details`,
`-flowto`, `-keyshortcuts`, `-label`, `-labelledby`, `-live`, `-owns`,
`-relevant`, `-roledescription`; not `aria-disabled`, `-errormessage`,
`-haspopup`, `-invalid`, `-hidden`, `-dropeffect`, `-grabbed`, nor
`title`). The element then takes its tag's role, not the next token:
`<h2 role="none button" aria-label="q">` is a heading. A named `<section
role="none">` is a region again, and scopes a header inside it.

**Disabled through ancestors** (`disabled.rs`, #3762, measured in Chrome
159). A `<button>`, `<input>`, `<select>` or `<textarea>` is disabled as
`rinch_dom::node_is_disabled_in_tree` says (its own `disabled` or
`data-disabled`, or a disabled fieldset's outside its first legend); an
`<option>` by its own, its parent `<optgroup>`'s or its `<select>`'s. A
`<fieldset>` or `<optgroup>` is never disabled itself. Any other element
is disabled only by rinch's own `data-disabled`: HTML `disabled` on an
element that is not a form control does nothing, as in Chrome (#3874). Then
`aria-disabled` (trimmed, any case): `true` disables the element, and a
focusable element inside it, the nearest `true` or `false` above deciding;
it never enables a natively disabled control. Nothing else inside a
disabled fieldset is disabled (a link, a `tabindex` div, text), as in
Chrome, and rinch's runtime focuses those too since #3771
(`node_is_disabled_in_tree` reaches only the fieldset's form controls), so
they offer `Focus`. What a node read above itself is
in its ancestors' `ClickGate` (below): a fieldset's, select's or
optgroup's disabling, and every `aria-disabled`, so a change re-derives the
subtree.

## The shell: one bridge per window

`crates/rinch/src/a11y/` (the `a11y` feature). Each `ShellWindow` makes a
`WindowA11y` on the first turn it has an OS window (`sync_a11y`,
`shell/rinch_runtime/actions.rs`); the
DevTools window (handle 0) has none; every other window, popups included, gets its own (#3677). `adapter.rs` holds the
platform adapter (`accesskit_unix` on Linux, a no-op elsewhere, a fake under
`cfg(test)`).

- **Activation** runs on the adapter's thread, under the adapter's lock: it
  sets `needs_full`, queues `RinchNativeEvent::A11yActivate` for the window
  (`EventFor::Window(handle)`) and returns `None`. The main thread installs the
  recorder and an `A11yTree`. Deactivation queues `A11yDeactivate`, which drops
  both. Actions arrive as `A11yAction` for the same window.
- **Sync**, after layout in `about_to_wait_inner`, for each window: the title
  and the scale factor, the editors handed over (each one whose `(doc,
  selection)` moved since this tree last got it, from
  `registry::all_editors()` filtered to the window's document), focus from the
  arbiter (`FocusTarget::Input`/`Select`/`Node`/`Editor` id, or the window).
  The update is built inside `update_if_active`: if `needs_full` is set there
  (an AT that left and came back), the whole tree is sent instead of the
  increment. If the window's document is replaced, the tree starts again on
  the new one.
- **Window focus and screen bounds** (#3677). The bridge is made with the
  window's focus as the app last heard it (`app.window_focused`): a
  `Focused` event before that turn reached no adapter. `Focused` events then
  go to it as they come. Its screen bounds (`WindowBounds::of`, in
  `a11y/adapter.rs`, read as `accesskit_winit` reads them: outer =
  `outer_position` + `outer_size`, inner = `outer_position` +
  `surface_position` + `surface_size`, physical px) are read only while an
  assistive technology listens (#3706; on X11 each read is a round trip):
  `WindowA11y::activate` sends them if the window moved since they were last
  sent (or they never were), and while it is active each `Moved`,
  `SurfaceResized` and `ScaleFactorChanged` sends them
  (`ShellWindow::note_a11y_bounds` → `WindowA11y::window_moved`). With no
  assistive technology a move only marks them stale. Never per frame. AT-SPI measures screen
  coordinates from the inner origin. Where no screen position exists both
  origins are sent as zero with the real sizes (what `accesskit_winit` does
  there), so screen coordinates equal window coordinates: a Wayland
  toplevel or layer surface (`outer_position` is unsupported there), and a
  popup, whose position is relative to its parent (rinch makes popups only on
  Wayland, where the parent's position is unknown too).
- **Actions** reach only a node this tree sent whose node, as last sent,
  offers the action (`A11yTree::action_target`), so a disabled control's
  click or a stale id is dropped. `WindowA11y::action` turns the request into
  an `A11yStep`; `RinchRuntime::apply_a11y_action` (`a11y_events.rs`) runs it
  on the window it came for, then sends that window a `ReRender`:
  - `Focus`: the script focus path with the ring (`RinchApp::a11y_focus`).
  - `Click`: focus it if it takes focus (`rinch_dom::effective_tabindex`,
    the rule the Tab order uses, moved into `rinch-dom` for this), then
    `activate_focused_node`, Enter's path.
  - `Increment`/`Decrement`: focus, then `ArrowUp`/`ArrowDown` key down and
    up through `dispatch_to_app`, so the control's own `onkeydown` steps it,
    or, for a native range or number `<input>`, rinch's own default action
    (`app/numeric_input.rs`, #3714), Chrome's: Chrome sends a native slider
    the same synthetic arrow keys. A node focus or a number's text focus.
  - `SetValue`: on a range `<input>`, the value sanitized onto its range and
    step (`StepRange::range_value`), and `oninput` then `onchange` when that
    changed it, with no focus move, as Chrome's slider takes it. Otherwise
    focus; only if the field took text focus, `SelectAll` then
    `InsertText` (or `DeleteBackward` for `""`) through
    `handle_input_edit_command`, so `oninput` fires and undo records it,
    then the change commit (`fire_focused_input_change`), so `onchange`
    fires at once: Chrome sets a field's value for an assistive technology
    with input and change events (#3714).
    `ActionData::NumericValue` (AT-SPI's `Value`) is written as the input
    serializes a number (`format_number`).
  - `ScrollIntoView`: `request_scroll_into_view`.
  - `SetTextSelection` in an editor: the editor's own ids, recovered by
    `A11yTree::editor_selection`.

  What a node offers (`actions.rs`): nothing when it is hidden; otherwise
  every element `ScrollIntoView`, disabled or not (Chrome scrolls a disabled
  control into view, and the shell checks only that the node is still there,
  #3773), and, unless disabled, `Focus` when it takes
  focus (and rinch's runtime does not hold it disabled), `Click` for the
  control roles, an own live `data-rid`, or a live `data-rid` on an ancestor
  (#3683: Chrome's "click ancestor", which
  it offers on everything inside a clickable element, text nodes included,
  since AT-SPI's filter makes the generic wrapper itself unreachable).
  `aria-disabled` and a disabled fieldset stop nothing (#3762): Chrome
  offers click-ancestor through them and a mouse click there reaches the
  handler. Nor does a `data-disabled` element: the browser does not know
  the attribute, and a mouse click inside reaches the handler. A `<div
  disabled>` is not disabled at all (#3874).
  Both tests are rinch-dom's, shared with the shell's click walks:
  `live_click_handler` (a `data-rid` whose handler was freed is passed by,
  as the pointer path and Enter pass it, #3770) and `click_is_blocked`
  (the node is on or inside a disabled `<button>`, `<input>`, `<select>` or
  `<textarea>`: then it offers no `Click` at all, whether the handler is
  inside the control or above it, as a click there reaches neither from
  the pointer or Enter, #3772). A freed handler changes no
  attribute, so the tree sees it at the element's next write; the shell's
  check at action time sees it at once. A disabled control does stop it, the one place rinch differs from
  Chrome's tree: Chrome offers click-ancestor on the text inside a disabled
  button and carries it out as a scripted `click()`, which runs the disabled
  button's own `onclick`, while a mouse click there dispatches nothing. The
  shell checks a `Click` again by the same rules before it clicks
  (`rinch_a11y::click_is_live`), a `ScrollIntoView` only for the node being
  there, and every other action by `node_is_disabled_in_tree`. Editor content inside a
  `data-rid` container never inherits `Click`: the editor supplies its own
  nodes (`editor.rs`), and they offer what the editor's tree gives them.
  Each element's `ClickGate` (a live handler, a disabled form control, a
  disabled fieldset or optgroup, its `aria-disabled`) is kept as last derived
  (`Sent::gate`); when a write changes it, its whole emitted subtree is
  derived again, as is a disabled fieldset's when its children change (its
  first legend may be another one now),
  `Increment`/`Decrement` for sliders and spin buttons that take focus: a
  native range `<input>`, a number one that is not read-only, or an app's own
  control (another `<input>` given one of those roles has no stepping keys),
  `SetValue` for text and number fields that are not read-only and for every
  range `<input>` (`readonly` does not apply to one). A native range or number
  input's numbers (`states.rs`) are the ones the input holds and steps from
  (`rinch_dom::form_control::step::StepRange`): a range's value sanitized onto
  its range and step, a maximum below the minimum read as the minimum, a
  number's value only when it parses as one, and no step for `step=any`. The runtime
  checks again before acting that the node is still there and enabled (a
  handler may have disabled it since the tree was sent), and steps only a
  control that took the focus.

### zbus and tokio (#3930)

zbus is one crate per build, and any crate can put it in its tokio mode (the
tray's ksni, rfd, an app's own D-Bus client). There it spawns with
`tokio::spawn`, which panics on a thread with no tokio runtime.
`accesskit_unix` starts its own thread, where rinch cannot enter a runtime,
so rinch builds it with its `tokio` feature, always: the thread then runs a
current-thread runtime, which zbus uses in tokio mode and ignores in
async-io mode (`accesskit_unix` ticks zbus's executor in both). The feature
does not itself turn on zbus's. On its default, `async-io`, any tokio-mode
build panicked as the adapter's thread connected.

`accesskit_unix` refuses to compile with both its features. An app with
another crate that turns on `async-io` of the same `accesskit_unix` version
gets that `compile_error!`. Where the feature is only a default
(`accesskit_winit` used directly), the app puts that crate on `tokio`. Some
libraries name it themselves, and then the app cannot (their published
manifests, 2026-12-29): `i-slint-backend-winit` 1.17 and 1.18, under Slint's
default `accessibility` feature, and `bevy_winit` 0.20, under Bevy's opt-in
`accesskit_unix` feature. Both ask for `accesskit_winit` 0.33, which is on
`accesskit_unix` 0.22 from 0.33.1. Such an app has to turn off the library's
accessibility or rinch's; the guide says how. Slint 1.19 (`accesskit_winit`
0.34) and Bevy 0.19 (0.32) name the feature too, of another `accesskit_unix`
version, so there the two do not meet; a version bump of ours can make them.
No choice of ours avoids the clash short of a fork.

**Known limits,** `accesskit_unix`'s and zbus's own, in code both modes share.
When the accessibility bus dies and another
takes its place, `accesskit_unix` puts the windows on the new one only after
`org.a11y.Bus` has said `IsEnabled` false and then true. Told only "true", it
joins the new bus with its windows missing (its adapters still count as
active); told nothing, it does not join. Turning the screen reader off and on
recovers the app, and so does restarting it. And if nothing owns or can
activate `org.a11y.Bus` when the app starts, a service started later is never
noticed; desktops with AT-SPI installed start it on demand. Fixes belong in
those crates.

`crates/rinch/tests/a11y_bus_3930.rs` runs an ordinary app on private buses:
accessibility wanted after the app started, no longer wanted, wanted again,
the accessibility bus killed under the app, and another bus at another
address. It runs in both modes on the feature-gated shard, where
`RINCH_3930_ZBUS_MODE` asserts the mode; `interface_thread_services_3893.rs`
has the tray in the same app.

The bridge's tests (`a11y/tests.rs`, `a11y/components_tests.rs` for the
components, `shell/rinch_runtime/a11y_events_tests.rs` for the actions,
`shell/rinch_runtime/a11y_window_tests.rs` for the focus seed, the screen
bounds and an action in a second window) run on
one landing line, `--features a11y,components,theme --lib a11y`. Nothing in
the workspace turns `a11y` on, so no other line does.

## Live regions

`live.rs`. `aria-live="polite"`/`"assertive"` sets `live`; without it,
`status`, `log` (polite) and `alert` (assertive) are live, and
`aria-live="off"` silences them. `<output>` is a `status`. `aria-atomic`, or
implicitly `status` and `alert`, sets `live_atomic`. A live `GenericContainer`
(a bare `<div aria-live>`) is sent as `Section`, because AT-SPI's adapter
filters generic containers and drops their change events. A region not named
by `aria-label` or `aria-labelledby` is labelled by its text (#3683: a `title`
becomes its description, a `<label>` or contents name gives way) (`text::subtree_text`, which records
the region as a dependency), since AT-SPI announces a live node whose name
changes: one text write inside the region re-derives it and renames it. So a
live `<output>` named by a `<label for>` is named by its text, not the label.
AccessKit 0.24 has no announcement API, so `aria-atomic="false"` still reads
the whole region.

## Tests

`tests/it/support.rs`'s `Harness` drives a `RinchDocument`, applies every
update to an `accesskit_consumer::Tree` (as a platform adapter does, so an
update naming an unknown node panics there), and after each sync compares the
consumer's tree with a fresh `A11yTree`'s full build (`dump`, every property,
ids left out since editor numbers depend on order). That comparison is the
check that the incremental path matches a rebuild; the counts each test
asserts (`sync() == Some(n)`) pin that it sends no more than it must.
