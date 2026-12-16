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
container's.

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
- **Actions:** `SetTextSelection` in an editor (the editor's own ids recovered
  by `A11yTree::editor_selection`). Focus, click, increment and set value are
  the next PR's.

The bridge's tests (`a11y/tests.rs`, and `a11y/components_tests.rs` for the
components) run on one landing line, `--features a11y,components,theme --lib
a11y::`. Nothing in the workspace turns `a11y` on, so no other line does.

## Tests

`tests/it/support.rs`'s `Harness` drives a `RinchDocument`, applies every
update to an `accesskit_consumer::Tree` (as a platform adapter does, so an
update naming an unknown node panics there), and after each sync compares the
consumer's tree with a fresh `A11yTree`'s full build (`dump`, every property,
ids left out since editor numbers depend on order). That comparison is the
check that the incremental path matches a rebuild; the counts each test
asserts (`sync() == Some(n)`) pin that it sends no more than it must.
