# Components: icons and container defaults

Read this page when your task touches: icons, List/Stepper/RadioGroup defaults, child insertion/removal observers, DropdownMenu/Popover placement, field labels and ids, the Slider (keys, ARIA, callbacks).

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## Icon System

There is **one** icon system: the **`TablerIcon` enum** in `rinch-tabler-icons`, which is also what every component's icon prop takes (`Option<TablerIcon>`). There is no `Icon` enum in the workspace — an older curated `rinch-core` `Icon` enum was removed, so treat any doc comment or snippet still showing `Icon::CheckCircle` as stale.

**The chrome glyphs the components draw themselves** (the close X, the chevrons, the check: `icons.rs`'s `close_icon_dom`, `close_icon_lines_dom`, `chevron_*_dom`, `chevrons_*_dom`, `check_dom`) are replaceable app-wide through the `IconSet` context (#2208). Each of those helpers first asks `replaced`, which reads `try_use_context::<IconSet>()` once, at render, and runs the slot's closure under `rinch_core::untracked_handler`; with no set or an empty slot it draws the built-in SVG as before. Where the built-in carried `width`/`height` (`close_icon_dom`) the replacement root is given them, and Accordion's gets the `rinch-accordion__chevron` class its rotation targets. A component's own icon prop is checked before the helper is called, so it still wins. `IconSet::tabler` drops Tabler's inline `1em` size so component CSS sizes the svg. Pinned by `crates/rinch-components/tests/it/chrome_glyphs_2208.rs`.

`TablerIcon` is **not** in the `rinch` prelude — the facade doesn't depend on `rinch-tabler-icons`. Any crate that names an icon variant (including one just passing `icon:` to a component) must depend on it directly.

**Add to Cargo.toml:**
```toml
rinch-tabler-icons = { workspace = true }
```

The crate generates the enum at build time from **vendored JSON committed under `crates/rinch-tabler-icons/data/`**, pinned to `@tabler/icons@3.36.1`, so it builds with no network. It only downloads from unpkg if a vendored file is missing or invalid.

**Usage:**
```rust
use rinch_tabler_icons::{TablerIcon, TablerIconStyle, render_tabler_icon};

#[component]
fn my_component() -> NodeHandle {
    rsx! {
        div {
            // Render an icon
            {render_tabler_icon(__scope, TablerIcon::Home, TablerIconStyle::Outline)}

            // Filled variant
            {render_tabler_icon(__scope, TablerIcon::Heart, TablerIconStyle::Filled)}
        }
    }
}
```

The `tabler_icon!` macro is a shorter equivalent when the icon is a literal variant name: `tabler_icon!(__scope, Home)` (Outline is the default style) or `tabler_icon!(__scope, Home, Filled)`.

For size, stroke width, or a CSS class, use `render_tabler_icon_with_options(__scope, icon, TablerIconOptions { style, class, size, stroke_width })` — all fields but `style` are `Option`, so `..Default::default()` covers the rest.

**Features:**
- **4,985 icons** (`ICON_COUNT`; iterate `ALL_ICONS`), every one available in Outline
- **Filled is a subset** — about 1,000 icons have real filled artwork. Asking for `TablerIconStyle::Filled` on any other icon silently falls back to its outline paths, so a glyph that still looks like an outline is expected, not a bug
- **Type-safe** - Use enum variants instead of strings
- **Scales with font size** - Icons carry a `0 0 24 24` viewBox and are sized `1em` unless you pass an explicit `size`, so they track the parent's `font-size`
- **Themeable** - Outline icons use `stroke: currentColor` (default `stroke-width: 2`), filled icons `fill: currentColor`
- **Offline build** - Generated from the vendored JSON in `data/`; no network needed

**Using with ActionIcon:**
```rust
// Pass the rendered icon as a child
ActionIcon {
    variant: "subtle",
    onclick: || do_something(),
    {render_tabler_icon(__scope, TablerIcon::Menu2, TablerIconStyle::Outline)}
}
```

**Sample Categories:**
- Navigation: `Home`, `ArrowLeft`, `ArrowRight`, `ChevronUp`, `ChevronDown`, `Menu2`
- Actions: `Plus`, `Minus`, `X`, `Check`, `Edit`, `Trash`, `Search`, `Settings`
- Status: `AlertCircle`, `AlertTriangle`, `CircleCheck`, `InfoCircle`, `CircleX`
- Communication: `Mail`, `Phone`, `Message`, `Bell`, `Send`, `Share`
- Media: `Photo`, `Video`, `Music`, `Microphone`, `Camera`, `PlayerPlay`
- Files: `File`, `Folder`, `Download`, `Upload`, `Copy`, `ClipboardCopy`

### Components with Icon Support

Every one of these props is `Option<TablerIcon>`. The `rsx!` macro adds the `Some(...)` for you, so write `icon: TablerIcon::Check`, never `icon: Some(TablerIcon::Check)`.

| Component | Icon props | Source |
|--------|-----------|--------|
| `ActionIcon` | `icon` | `action_icon.rs:122` |
| `Alert` | `icon` | `alert.rs:161` |
| `Notification` | `icon` | `notification.rs:113` |
| `AccordionControl` | `icon` | `accordion.rs:251` |
| `Blockquote` | `icon` | `blockquote.rs:25` |
| `List`, `ListItem` | `icon` | `list.rs:109`, `list.rs:233` |
| `Stepper` | `completed_icon`, `progress_icon` | `stepper.rs:143`, `:150` |
| `StepperStep` | `icon`, `completed_icon`, `progress_icon` | `stepper.rs:544`, `:546`, `:548` |
| `NavLink` | `left_section`, `right_section`, `chevron_icon` | `navlink.rs` |
| `Breadcrumbs` | `separator_icon` | `breadcrumbs.rs` |
| `Pagination` | `first_icon`, `previous_icon`, `next_icon`, `last_icon` | `pagination.rs` |
| `DropdownMenuItem` | `left_section`, `right_section` | `dropdown_menu/parts.rs:123`, `:138` |
| `Tab` | `left_section`, `right_section` | `tabs.rs:397`, `:399` |

The `Tree` component takes its icons through data rather than a prop: `TreeNodeData::icon` (`tree/mod.rs`), set with the `with_icon(TablerIcon)` builder.

`List` and `ListItem` also take `icon_node: Option<SectionRenderer>` (#2207), a marker node of the app's own (pass `Some(renderer)`), which wins over `icon` on the same component. Both reach the item through one private `Marker` enum (`list.rs`), so the default-icon patch below treats a list's node exactly as its Tabler default: once per item at render and again for late items, the renderer called once per item, an item's own `icon` or `icon_node` winning, and a defaulted item (`data-list-icon`) taking a new list's marker when it moves.

**`List::icon` and the two `Stepper` icons are container *defaults*, and they
work by patching the rendered children** (#707). A parent component renders
*after* its children — the rsx macro builds the children into a `<template>` and
hands the finished nodes to `Component::render` — so nothing a container knows
can reach an item as a prop. `List` therefore finds each `.rinch-list__item`
that carries no icon of its own and rebuilds it into the layout `ListItem` would
have built; `Stepper` replaces the glyph in each step icon box that its
`StepperStep` marked `data-icon-fallback`. **The item's own icon always wins**,
and `Stepper::progress_icon` stands in for the *`progress_icon`* a step did not
set, which therefore outranks that step's plain `icon` exactly as its own
`progress_icon` would have. All three were declared and read by nothing until
#707; the doc example on `Stepper` (`completed_icon: TablerIcon::CircleCheck`)
is one of the things that now does what it says.

**`Stepper::active` travels the same way** (#709): one pass gives each step the
index of its position and the state that position has against `active` — before
it completed, at it in progress, after it inactive. A step that named a `state`
or a `step` of its own keeps it, and `data-state` is what carries that ask,
because `state: String` renders an explicit `"inactive"` and an unset field into
the same class. A closure prop (`active: {|| sig.get()}`) re-renders the whole
component, children included, so the derivation simply runs again. The delicate
half is the icon: a step draws its icon *before* its parent exists, and the icon
for a state it was moved into is a `TablerIcon` in its props rather than anything
in its DOM. So a step with no `state` of its own renders those icons and leaves
them in its icon box as **hidden alternates**
(`.rinch-stepper__step-icon-alt`, `display: none` inline *and* from the sheet);
the parent promotes the one it needs. Promotion re-parents
**before** clearing the box, and a glyph that is gone for good leaves by
**`discard`** (#719) because `rinch-web` compiles this crate. Those
two facts are one fact: a `discard` retires the whole subtree, so discarding a
wrapper that still held the promoted glyph would retire the glyph with it. The
selection family **acts now** (issue #737): `Stepper::on_step_click` fires with
a step's 0-based position when it is clicked or activated (Enter/Space) on a
step the stepper considers reachable — a strictly **completed** step (`position
< active`) by default (Mantine's `shouldAllowSelect`: `state === 'stepCompleted'
|| allowNextStepsSelect`, and the active step's own state is `'stepProgress'`,
not `'stepCompleted'` — so `active` itself is *not* reachable by default).
The active step and every step past it need `allow_next_steps_select` or the
step's own `allow_step_click`/`allow_step_select`, and `StepperStep::disabled`
(`data-step-disabled` on the step) always wins over every grant. A step is a
`<div>`, on which HTML `disabled` does nothing (#3874), so it says it is
disabled through `aria-disabled="true"`, on its icon box (unless it is
drawing an `icon_section`: the loader, tick or progress icon in its place is marked,
`settle_icon_disabled`) and on the label and description it wrote from strings. Never on the step or its body: an
`aria-disabled` covers every focusable element inside, and with
`content_for_active_only: false` the step holds its content, whose buttons
work. The wiring is done by the same `settle_steps`
pass that derives state and index, in `settle_step_clickability`: a reachable
step gets `tabindex="0"`, `role="button"` and a `data-rid` — the same shape
`Tree`'s own rows use for generic keyboard activation, no
`register_focus_target` needed — and loses all three, **and the clickable
class**, the moment a sibling insertion or removal shifts it past `active`
with nothing else granting it (a step's own ask is the one thing that keeps
the class regardless of position). The handler is registered once per step
**per stepper render**, lazily (#1428: it closes over that render's
`on_step_click`, so the step's record names who registered each id; a step
moved to another stepper is wired to that one and stops calling the first, and
one moved into a stepper with no callback loses its `data-rid`, `tabindex`
and `role`, and the clickable class unless the step asked for it itself or
that stepper's `allow_next_steps_select` grants it past `active`; an entry
whose handler is gone is pruned at the next registration, and a handler a
late pass registers is owned by the stepper's render, not by the code that
made the insertion, so both go when the stepper unmounts; a wired step moved
out of **every** stepper keeps its wiring, #1453), and reads the step's
*current* position back from the DOM at **click**
time rather than closing over the position it saw when it registered (the
#714 pattern: a late insertion or removal can renumber a step after its
handler is wired, issues #716/#745). With no `on_step_click` set, nothing is
wired and every behaviour `allow_next_steps_select`/`allow_step_click`/
`allow_step_select` had before #737 — the class, and only the class — is
unchanged.

**A container default reaches a child that arrives after the container rendered**
(#716), **and a container that counts positions is re-derived when one leaves**
(#745). The parent patch is still there and still runs first — a parent
component renders *after* its children, so nothing a container knows can travel
as a prop — but the container also registers
`rinch_core::dom::on_child_inserted` against its own root, and the four
`NodeHandle` verbs that put a node into a tree (`append_child`, `insert_before`,
`insert_after`, `replace_with`) tell **every** registered ancestor, nearest
first, synchronously. An `insert_before` or `insert_after` that changes
nothing (a reference that is not the parent's child, a node already in that
place) tells no observer (#4000). So a `for` reconcile, a `show_dom` branch and a hand-rolled
`append_child` all land with the default in place before the frame is laid out,
with no deferred queue and no drain site in any host — which is what the
alternative would have needed, since `queue_main_callback` takes a `Send`
closure (a `NodeHandle` is `!Send`) and `rinch-web` drains it nowhere.

**An insertion observer is a cost on every insertion of its thread**, not only
beneath its root: once `INSERT_COUNT` is above zero, each `NodeHandle`
insertion walks its parent's ancestors through the registry. So a container
registers one only for a default it really has to give. `SortableList` (#3062)
registers one for good only with `keyboard` (a late item becomes a Tab stop,
`offer_keyboard`). A plain list registers one only while the pending focus
request names it (`sortable/focus.rs`): a keyboard drop into it, or a lift
re-rendered over it, asks for the moved item to be focused once it is drawn
(`request_focus`), which watches every plain list of the request's group (and
id, when it names one) under a `Scope` of its own, and a plain list drawn
while a request names it (`watch_if_named`) watches too. The watch is released
when the request is satisfied (the list sees the item, `see_items`, or the
timer finds it, `try_pending_focus`; a drop's request only once the list's
order shows the drop applied, `sortable/landing.rs`), replaced by a newer
request, dropped at the next drag (`begin`), when the focus leaves the lifted
item while it is still connected (`leave_entry`), or when its list unmounts
(`list_gone`). A request
whose lists have all gone goes on the next turn of the event loop, not at
once: a list re-rendered as a new node may go before its successor is drawn,
and the request is for the successor. `rinch_core::dom::insert_observer_count`
(hidden) is what the tests count (`sortable/focus_tests.rs`,
`rinch/src/app/tests/sortable_2091_tests/keyboard.rs`).

The `tabindex="-1"` lent to a focused item that has none (`lend_tabindex`) is
recorded in `LENT_TABINDEX` with the focus-leave entry that takes it back. The
item's cleanup forgets the record (`forget_lent`); a lend sweeps the records
of items the document has **retired** (`NodeHandle::is_retired`: discarded,
or freed by `set_inner_html`, by a route that ran no cleanup), never of items
that are only detached: one taken out and put back is the same node and still
holds the lend, which its entry takes back when the focus leaves.

`Breadcrumbs` takes both halves too (#2193): its separators are real
`aria-hidden` spans appended to every item but the last, so a crumb that arrives
or leaves changes which item needs one. `settle_separators` is idempotent — it
writes only a missing or extra separator — and each write lands inside an item,
which both halves decline (the item class is the boundary), so a settle never
starts another.

`rinch_core::dom::on_child_removed` is the other half, fired by the four verbs
that take a node **out** of a tree (`remove_child`, `remove`, `discard`, and
`replace_with` for the node it displaces) plus the implicit detach an insertion
verb performs when handed a node that already has a parent — which is the only
thing that tells a container a child *moved away*. No batch moves a node:
`UpdateBatch` / `DomUpdate` (both in the prelude) carry **property writes only**
(`SetText`, `SetAttribute`, `RemoveAttribute`, `SetStyle`) since #756, which
removed their `AppendChild` / `InsertBefore` / `RemoveChild` / `ReplaceNode`
variants — `apply` takes a `&mut dyn DomDocument` and could not notify, so a
node moved through a batch reached no observer. `apply` is still the literal
backend call per arm: `SetAttribute` is not `write_attribute` (no boolean
rule), and no pending effect is flushed first. **A write that replaces a child
list fires the removal half too** (#1440): `NodeHandle::set_text` on an
**element** (it orphans every child — the ones the element's own render built
are discarded when its scope goes, #1487 below; told only when the list
changed — an
element whose only child is a text node loses none on any backend (on
`rinch-dom` "only" among its own children: its generated `::before` /
`::after` boxes do not count, and stay, #1630): `rinch-dom`
writes that node in place, where it used to orphan it and mint another per
write, and the mock and a browser list no child for it) and
`NodeHandle::set_inner_html` (it frees them; it also drops the
observers registered on the freed nodes, whose ids `rinch-dom` re-issues to the
markup it parses). Each fires once, with the node whose children went, and
neither fires the insertion half for what arrives. While no removal observer is
registered on the thread `set_text` pays one `Cell` read; with one, a text node
(every reactive `{|| text}`) pays a kind check (`DomTree::is_text_node`,
default `false`; one JS getter on the web) and no child-list read, an element
one read, two when it had children. `MockDomDocument` orphans / retires the
children as the backends do. Not notified: a batched `DomUpdate::SetText` over
an element's children — `apply` holds the document mutably borrowed, and an
observer edits the tree through `NodeHandle`s that borrow it again — so write
over an element's children with `NodeHandle::set_text`. Pins:
`late_child::tests::*_written_over_an_elements_children_*`,
`rinch-dom/tests/it/images_and_svg/child_list_replaced_1440_tests.rs`,
`rinch-components/tests/it/stepper_text_over_children_1440.rs`. The two halves are separate
registrations: `Stepper` takes both, `List` and `RadioGroup` only the first,
since neither of their defaults can be changed by a row going away.

**The removal half is handed the node the subtree LEFT — its former parent —
not the node that went**, and that asymmetry is forced rather than chosen. A
removed node is detached, so it has no ancestor chain for an observer's boundary
test to walk, and after a `discard` the backend may have retired it (`remove`
and `discard` are one verb to a `for` reconcile). Every removal verb therefore
reads that parent *before* it mutates the document; a `Cell` counted separately
from the insertion one keeps an app whose containers only care about arrivals
from paying that read. A reorder **inside** one parent fires the insertion half
only: the child set is unchanged, and firing both would make an idempotent
container re-derive twice per moved row.

The pieces that follow from it:
- **The boundary is the observer's own question.** Every registered ancestor is
  told, because two containers of *different* kinds can nest; each declines a
  node whose chain up to it crosses one of its own items, which is its
  render-time walk's rule read upwards. A `List` inside another list's item owns
  its own rows.
- **A callback's own edits do not call it back.** Dispatch is suppressed for the
  duration of a callback; without that, a container that patches the subtree it
  watches recurses without bound (measured: stack overflow).
- **An observer is released by the ambient scope's `on_cleanup`**, the #147
  discipline, and by `NodeHandle::discard` on the container — a discarded id may
  be reissued. The cleanup releases **its own registration**, by a token, not
  whatever stands under the node's id when it runs (#1490): `rinch-dom` hands a
  freed id to the next node it mints, and a cleanup that forgot by
  `(doc, id)` dropped the observers of the container now holding the id (a
  second `on_child_*` call on one node was dropped the same way by the first
  call's scope). `register_focus_target` releases by token too. The editor
  registry (`unregister_editor`, and its blink clock) still releases by
  `(doc_key, container id)` (#1498).
- **A child moved between containers re-resolves**, because a container marks
  what it supplied (`data-list-icon`) and never touches what the child asked for
  itself.
- **`Stepper` re-runs its pass over the whole list, not just the newcomer**: an
  insertion renumbers the steps after it and can restate them. The pass walks
  every step and **derives only the ones the change moved** (#748): a step
  carrying this render's `data-stepper-settled` (a per-render id,
  `Derivation::settler`) and still standing at its `data-step-position` is
  passed over, since everything the pass gives a step follows from the
  stepper's props, the step's position and what the step asked for when it
  rendered. So a step's own asks (`data-step-disabled`, `data-state`, `data-step`) are
  read when it is derived, and a hand edit of one on a settled step is not seen
  until the step moves. That pass is idempotent by
  construction — `data-step-derived` says who wrote an index, `data-icon-has`
  records the step's icon *props* rather than what it drew, `data-icon-live`
  names the content key showing — and a glyph the step's props supplied is
  **parked** hidden rather than discarded when it stops being drawn, since a
  later insertion — or a keyed `for` **reorder**, which repositions a live node
  with `insert_before` and can move it *backwards* — can want it back. Every
  alternate is kept while the stepper owns the step's state; one that named its
  own `state` keeps none. A **removal** runs the same pass for the same
  reason, through `on_child_removed` (issue #745): a step that goes moves every
  step behind it backwards, which renumbers it and can restate it.
- **The content region (issue #2195).** `Stepper` renders a
  `.rinch-stepper__content` region after `.rinch-stepper__steps`, and every
  pass ends with `settle_content`: the active step's
  `.rinch-stepper__step-content` is **moved** into the region (its children are
  live nodes, so never copied), remembered with its step and its place in the
  step's `.rinch-stepper__step-body` (its last child, under the label), and
  moved back as soon as another step is at `active` or its step
  is no longer in the list — so a removed step carries its content away. A
  step that was **discarded** (a `for` row discards the step it built) is asked
  with `NodeHandle::is_retired`, and its shown content is discarded too: the
  step's recursive discard cannot reach content that sits in the region, and
  putting it back into a retired step left it alive and attached to nothing.
  Content something else took out of the region is forgotten (neither put back
  nor discarded: it is the app's). `content_for_active_only: false` skips the
  move altogether, and each step shows its content where it renders it, in its
  body: under the label, so a vertical stepper reads as a timeline (the content
  beside the icon and connector, not a third column right of the label, which
  it was while the wrapper was the body's sibling in the step's row) and a
  horizontal step's centred column grows to the content's width. The stepper
  then carries `rinch-stepper--content-in-steps`,
  which sets `--rinch-stepper-step-content-display: block` for its own subtree
  (each stepper sets the property, so a nested one follows its own setting,
  which a descendant selector would not). `StepperCompleted` blocks
  are moved into the region on every pass whatever `active` is, and shown only by
  `rinch-stepper__content--completed`, set while `active >= steps.len()`: left
  among the steps a block would be the last step's sibling, and that step would
  stop being `:last-child` (and draw its separator). A step content's move is
  out of and back into its step, a boundary the stepper's late-child observers
  decline; a completed block's move out of the steps container happens either
  in `render`, before those observers are registered, or inside one of their
  callbacks, where late-child dispatch is suppressed. An empty step content is `:empty` and hidden
  in the region too. Pins: `tests/it/stepper_content_2195.rs`, and the real
  stylesheet in `rinch/src/app/tests/stepper_window_2195_tests.rs`.
- **A `StepperCompleted` is not a position, and neither is anything inside it**
  (issue #741). The step walk skips that block: it is what a stepper shows
  *instead of* its steps once they are all done. It used to walk straight into
  it, re-deriving a nested stepper's steps at the outer stepper's indices.
  **A skip, not a stop** — Mantine writes `Stepper.Completed` last by convention
  but does not require it and never stops counting at it, so the count runs
  straight across the block and a step after it is a position like any other.
  Reading it as terminal makes a stepper whose block is written *first* derive
  nothing at all: no step numbered, every step inactive, two steps both drawing
  the number `1`.
- **Cost:** one `Cell` read per insertion (and one per removal) while **nothing
  on the thread** is registered for that half — the counts are thread-local, not
  per document, so one live container anywhere makes every insertion in every
  document on that thread pay an ancestor walk. That walk is **0.12 µs** per insertion at depth 8 (0.16 µs at
  depth 1, 0.56 µs at depth 32 — roughly 0.013 µs per level), measured on 5000
  appends, software build, best of 40. A registered **removal** observer costs
  about the same per removal (+0.13 µs at depth 8, against a 0.54 µs
  `MockDomDocument` detach) and adds **+0.02 µs to every insertion** on the
  thread, for the parent read an insertion verb makes to find out whether it is
  moving a node out of somewhere. `Stepper` is the one container whose own patch
  walks every item per change. A step already settled where it stands costs
  three attribute reads and no write (#748), so what a change costs beyond that
  is the steps it moved: one for an append, none for a removal from the end,
  every step behind it otherwise (three writes each when only renumbered).
  Counted on `MockDomDocument`, appending to a 40-step stepper went from 1005
  attribute reads and 126 attribute writes to 142 and 4, and growing one from 0
  to 40 steps from 2650 writes to 238 (239 since #2195: the step that makes
  `active: 3` a real step takes the content region out of `--completed`, one
  class write). Growing or shrinking one step at a time
  is still quadratic in the three reads, and a `for` row edited in place still
  renumbers the steps behind it twice (an insertion, then a removal).
  `crates/rinch-components/tests/it/stepper_cost_748.rs` pins the per-step
  figures as differences between a 10-step and a 40-step stepper (three reads
  per settled step, three writes per renumbered one, writes that do not grow
  with the size) and the append and growth totals quoted here; the other
  absolute counts are not pinned. `stepper::differential_tests` and
  `stepper::extended_differential_tests` compare the pass with one that derives
  every step, tree for tree, over random histories (insert, remove, move,
  replace; nested steppers, stash and re-insert, moved wrappers and completed
  blocks, re-render with new props).

`RadioGroup::size` and the `Stepper` props are the same shape.

Paths are relative to `crates/rinch-components/src/`. `ActionIcon`'s `icon` prop is a convenience that renders the icon for you as Outline, sized from the component's own `size` prop. It is **mutually exclusive with children** — `loading` wins, then `icon`, and children render only if neither is set — so pass a rendered icon as a child (not via `icon:`) when you need a filled or custom-sized glyph.

## Dropdown placement (#1764)

`DropdownMenu` and `Popover` keep their dropdown inside the viewport through
`rinch-components/src/floating/` (`floating::arm`, called from each
component's `render` after the effect that shows the dropdown). The dropdown
stays an `absolute` child of the component root — no portal, so nested menus,
the `--opened` CSS hooks and scrolling with the page are unchanged.

- **Decision:** `floating::decide` (pure, unit-tested): preferred side if the
  dropdown fits inside the viewport there, else the opposite side if it fits,
  else the side with more room keeping `EDGE_MARGIN` (8px) with a cap (top and
  bottom sides only); on the cross axis, a dropdown that runs past an edge is
  clamped to `[8, viewport - 8 - size]`, one that fits is not moved. Each
  correction is a switch (`floating::Collision`, #2168): without `flip` the
  dropdown stays on its side, capped there when it does not fit; without
  `shift` it keeps its natural cross position; `padding` replaces the 8px.
  `Popover` exposes them as `flip`, `shift` and `collision_padding`;
  `DropdownMenu` uses the defaults. `floating/geometry.rs` holds the decision,
  `floating/style_record.rs` the written-style record, `floating/mod.rs`
  the effects.
- **Application:** inline insets on the dropdown element (the side at `100%`,
  the cross axis in px) plus the measured width as `max-width` and
  `box-sizing: border-box`, and
  `max-height`/`overflow-y` for a cap. Each property written is recorded with
  the inline value it replaced (`floating::write`); the next open, and an
  uncapped re-place for the cap, take back only those (`floating::restore`):
  the caller's value comes back, or the property goes, and one the caller
  wrote since is left alone. So the dropdown is measured under the caller's
  own `max-height`/`width`, and a cap is written only below it (review of
  #1812). The width is not written: an absolute box's shrink-to-fit width
  depends on its `left`, so a placed one would re-wrap, and a pinned `width`
  hid content that got narrower (#3690/#3696). The dropdown rules read
  `width: var(--rinch-popover-width, var(--rinch-floating-auto-width,
  auto))` (`--rinch-dropdown-menu-width` for `DropdownMenu`), and the
  placement writes `--rinch-floating-auto-width: max-content` inline
  (`floating::place::AUTO_WIDTH`). A dropdown sized by its content is then
  laid out at `max-content` under its measured `max-width`, which is its
  measured width whatever its `left` and narrows with its content, as
  Floating UI's unpinned element (with the `width: max-content` its docs
  recommend) does; a width the caller set (the `width` prop, an inline
  `width`, a stylesheet rule) wins over the fallback as it does over `auto`
  and stays. The rules reset the property (`initial`), so a dropdown nested
  inside does not inherit it: inherited, a closed inner dropdown (hidden,
  laid out) took the outer one's `max-content`, counted in the outer one's
  overflow, and the outer one was measured again on every layout. Writing the insets inline on every open,
  not only when something moved, is what keeps a nested menu's panel immune
  to the outer root's position class: the position rules are descendant
  rules, so an outer menu flipped to `--top` would otherwise pull an inner
  `--bottom` panel up as well. The root's class is swapped to the side used
  (the caller's class or its flipped twin). Never a `transform` on the
  `DropdownMenu` panel: in a browser a transformed panel contains a nested
  menu's `position: fixed` backdrop. `Popover`'s offset moved from
  `translateY`/`translateX` to a margin so a flip does not run its `transform`
  transition.
- **Timing:** on each rising edge of the open state the previous placement is
  cleared and the dropdown measured with `bounding_rect()`. In a browser that
  lays out on demand, so it is placed in the same task. On desktop
  `layout_pending()` is true right after the open's class write; the dropdown
  is then measured from its `bounds_signal()` after the next layout, and
  `RinchApp::settle_bounds_writes` lays the placement out before the frame is
  painted.
- **Following while open (#3662):** each open runs in its own `Scope`
  (`floating::open_session`), disposed on close, which owns three signals:
  the dropdown's and the root's `bounds_signal()` and the root's
  `viewport_signal()` (`NodeHandle::viewport_signal`, published after each
  layout on desktop by `refresh_bounds_signals` and from the rAF refresh in
  `rinch-web/src/bounds.rs`). An effect run used to own them, but an
  effect's run is not a scope (what it makes belongs to the component), so
  until #3662 they outlived the close and every closed popover stayed
  registered. `floating::place::follow` decides what a wake means: the root
  resized, or the dropdown's height is not the one its last placement
  expects (`Expect`, as of the last layout when one is pending), means
  measure again (`remeasure`: placement cleared, the dropdown's bounds
  signal zeroed so the next layout wakes it); so does a viewport that
  changed size, since the `max-width` written hides a caller's
  `max-width` in `vw` (review of #3690's fix). The size compared is the
  published one (the viewport signal's value), never one asked of the page
  during a measurement: in a browser that lays the dropdown out unplaced,
  and a page scrollbar it shows there is gone once it is placed. For the
  same reason the placement itself reads the viewport again once written
  where the geometry is current (the browser) and, when it differs, places
  the dropdown once more in it (#3742): its place is decided in the page
  its placement leaves, as Floating UI's `computePosition` reads the
  clipping rect with the element where it was put; without this it sat a
  scrollbar's width too far in, or flipped early. A side change across the
  two is reported once. The root
  moved means place again from the measured size. A height a width cap re-wrapped is
  adopted, not measured again (that would loop). A dropdown narrower than
  its written width is placed again from its new width and the height it
  wraps to there (#3690/#3696): its content narrowed, or a caller's
  shrink-to-fit `width: auto` has less room where it was placed (measured
  again, it would loop). The `max-width` written stays the measured width
  (`Open::measured_w`, or the cap below it), not that narrower one, so a
  dropdown wider than the width it last took, up to the measured width, is
  placed again from that (#3743): content that widens back, or a
  shrink-to-fit width given room again where it is now, widens it again as
  Floating UI's unpinned element would. The width taken is the laid-out
  one, so a placement from it re-wraps nothing.
  Content that only wants more width at the same height (#3675) changes
  nothing under the written `max-width`, so a fourth signal sees it: the dropdown's
  `scroll_size_signal()` (`NodeHandle::scroll_size_signal`, published with
  the bounds signals on both backends). Its registry
  (`rinch-core/src/reactive/scroll_size.rs`) is walked one document at a
  time: an owned entry leaves with its owner (a cleanup on it), so a
  refresh reaps only its own document's dead entries and none is stranded
  by a document that stops refreshing (#3696; it used to sweep every
  document's on each refresh). What is left when a document dies, an
  ownerless (app-lifetime) entry above all, goes with it: the scroll-size,
  bounds and viewport registries are `doc_keyed!` and `forget_doc` sweeps
  them (#3744, `reactive/doc_nodes.rs`). An entry that leaves before its
  owner (swept, or reaped once its signal is gone) takes its cleanup back
  (`on_cleanup_removable`), so a long-lived owner keeps nothing of it.
  `follow` measures again when the content runs further past the width (`scrollWidth - clientWidth`) than it
  did when last seen under the same written width and cap (`Overflow`). The
  measurement records the first sight, at the measuring position, which the
  first wake after a placement of the same width and no cap is compared
  with: scroll sizes do not depend on the position (rinch-dom's are not
  rounded; in Chrome and Firefox, at device pixel ratios 1 to 2, whole-pixel
  `scrollWidth - clientWidth` was measured not to move with a fractional
  `left` or a 0.01px rounding of the width, #3690). Under a new width or
  cap the first sight is only recorded, as a cap written can make content
  run past (a classic scrollbar takes room), and a width cap below the
  measured width is not followed (content past it scrolls).
  `Floating::on_side` reports a change of side (a `Popover`'s
  `on_position_change`).
- **`auto_size`** (`Collision::auto_size`): the cap applies on every side
  (a left or right dropdown is capped in width, `overflow-x: auto`), and on
  the cross axis to the viewport less the padding (`Decision::width_cap`).
- **Viewport on the web:** a classic page scrollbar appearing or going
  changes `clientWidth`/`clientHeight` without a window `resize`;
  `rinch-web/src/bounds.rs` listens to `visualViewport`'s `resize` for it
  (#3675; Chrome 159 and Firefox 160 fire it for both bars).
- **Not done:** clipping ancestors as a boundary; content that widens inside a
  scroll container of its own within the dropdown (only the dropdown's own
  scroll size is watched), or in the same layout as a placement that wrote a
  new width or cap (recorded as that placement's overflow); a scaled ancestor (the shift is written in CSS px); `DropdownMenu`
  `left`/`right` positions (no rules). A host with no geometry
  (`viewport_size()` `None` and no layout pending, the mock document) places
  nothing.

Pins: `rinch/src/app/tests/dropdown_viewport_1764_tests.rs` (desktop, the issue's
measured cases, nested menus), `rinch-web/tests/it/components/dropdown_viewport_1764.rs`
(Chrome 155, Firefox 155), `floating::geometry::tests`, and for the switches
`popover_light_dismiss_2168_tests::flip_is_an_option`; following while open
and `auto_size`, `rinch/src/app/tests/popover_replace_3662_tests.rs` (with
#3675's width-only growth and trigger resize), and in a browser
`rinch-web/tests/it/components/popover_replace_3662.rs` and
`popover_follow_3675.rs` (width-only growth, page scrollbars) and
`popover_follow_3690.rs` (narrowing content; no measurement for a move with
fractional overflow, with a positive control; none for a page scrollbar
only a measurement shows), `popover_follow_3742.rs` (placed in the page a
measurement's scrollbar left; a shrink-to-fit dropdown widening back, with
its desktop twin `popover_widen_3743_tests.rs`), with #3690/#3696's narrowing, caller-width,
shrink-to-fit `width: auto`, viewport `max-width` and nested-dropdown cases
on desktop.

## Field labels and ids

**A labelled field component names its field by id** (issue #2034).
`TextInput`, `Textarea`, `NumberInput`, `PasswordInput`, `ColorInput` and
`Select` render their `<label>` *beside* the field, so without `for` the label
labels nothing (it has no labelable descendant) and a press on it focused
nothing on either backend. `src/field_ids.rs` (`FieldIds`) is the one copy of
Mantine's `Input.Wrapper` markup: the field gets the `id` prop, else a
generated `rinch-field-{n}` from one process-wide `AtomicU64` (unique across
instances, component kinds, re-renders and windows); the label
`id="{id}-label"` and `for="{id}"`; the description and error
`{id}-description` / `{id}-error`; the field `aria-describedby` naming the
error then the description, and `aria-invalid="true"` while an error is shown.
A quoted `"id"` root attribute still lands on the wrapper (the macro writes it
after `render`), so the field's id is the bare `id` prop.

`Select`'s trigger is a `div role="combobox"`, not a labelable element, so a
`for` would reach it on neither backend: `wire(.., labelable: false, ..)`
writes no `for`, the trigger names the label in `aria-labelledby`, and the
label carries its own `data-rid` that focuses the trigger (not when disabled;
it does not open the list). The other five rely on the backend's label
activation — the browser's own on the web, #866's on desktop.

So the two answer a label press differently. A press on `ColorInput`'s label
**opens its dropdown**, on both backends: the activation's synthetic click on
the `<input>` bubbles to the input group's toggle `data-rid`. A press on
`Select`'s label only focuses the trigger and leaves the list shut, as native
`<select>` and the ARIA combobox pattern do (Mantine's `Select` is an `<input>`
whose `htmlFor` click reaches its toggle, so it opens there; rinch does not
match Mantine on this).

Pins: `rinch-components/tests/it/field_label_for_2034.rs` (markup, uniqueness,
app id), `rinch-web/tests/it/focus/field_label_focus_2034.rs` (Chrome and Firefox),
`rinch/src/app/tests/field_label_2034_tests.rs` (desktop, through #866's label
activation).

`Slider::label` is the value bubble over the thumb, not a field label, and is
left alone; `Checkbox`, `Radio` and `Switch` wrap their `<input>` in the
`<label>`, so they need no `for`.

## The shared loader (#2197, #2205)

`Loader` is the one spinner. A loading `Button`, `ActionIcon` and `StepperStep`
each render a slot element (`.rinch-button__loader`, `.rinch-action-icon__loader`,
`.rinch-stepper__loader`) with a `Loader` inside it, through
`loader::render_component_loader`. Each slot's stylesheet sizes the inner
`.rinch-loader` and sets `color: inherit` on it with a two-class selector, which
outranks the loader's own one-class size and colour rules: the loader draws in
the host's text colour, not the primary colour (a filled button's background).

What a loader draws is decided in `Loader::kind`: its own `custom`, then its own
`r#type`, then the `LoaderDefaults` context (`custom`, then `r#type`), then oval.
The context is read with `try_use_context` at render, so it reaches every
loader rendered after `create_context`, including those the components above
draw. `StepperStep` has `loader_type` but no per-step custom renderer; a custom
stepper loader comes from the context.

A loading `Button` wraps its children in `.rinch-button__label` (hidden by
`.rinch-button--loading .rinch-button__label`, so the width holds) and only then;
an idle button's children stay directly under the `<button>`, the tree it always
had. Until #2197 neither element was created and the spinner rule matched
nothing (#1334).

`Button` writes no `type` unless given one (HTML's default, `submit`);
`ActionIcon` and `CloseButton` default to `type="button"`. `CloseButton`'s glyph
size is the custom property `--rinch-close-button-icon-size` on the svg, spent by
the one-class rule `.rinch-icon--close`, so an app's own rule outranks it; it
was an inline `width`/`height` before #2199. The fixed English names became
props with the old string as the empty default: `Loader::aria_label`
("Loading"), `CloseButton::aria_label` and `Alert::close_button_label`
("Close"). Pins: `rinch-components/tests/it/button_loading_1334.rs`,
`rinch-components/tests/it/loader_and_labels_2205.rs`, and the computed-style check
`rinch/src/app/tests/decorative_pseudo_773_tests.rs::a_loading_button_draws_the_shared_loader_in_its_text_colour`.

## Component colour variables (#2200, #2201, #2204)

`Alert` and `Badge` take any colour, not only the names they had rules for.
Every variant's rule reads the component's custom properties
(`--rinch-alert-color`, `-light`, `-light-text`, `-light-strong`,
`-filled-text`, `-outline-text`; `--rinch-badge-color`, `-light`,
`-light-color`, `-text`), and the value is set in one of two places:

- a **built-in name** sets them from the stylesheet: Alert's six classes
  (`.rinch-alert--blue` …, so `info`/`success`/`warning`/`error` still map onto
  them) and Badge's fourteen `[data-color]` rules. The rendered tree for those
  names is unchanged (no inline style), and their shades are the ones the old
  per-variant rules named: `rinch/tests/it/component_colors_2200.rs` paints each
  against a swatch of the old value, beside #2879's light-scheme test;
- **any other colour** sets them inline through `style_string()`, from
  `color_utils::color_tokens`: a raw CSS colour (`is_raw_css_color`) is the
  solid colour with a 10% `color-mix` tint for the light background, `primary`
  reads `--rinch-primary-color` and its `-light…` tokens, and any other name
  reads `--rinch-color-{name}-6` / `-light…`, so an app's own token family
  named that way works too. Its `contrast` (the text on the solid colour,
  Alert's `-filled-text` and Badge's `-text`) is `white` or `black` computed
  from a raw colour, and a name's family token with a `white` fallback
  (`var(--rinch-color-{name}-contrast, white)`,
  `var(--rinch-primary-color-contrast, white)`). It and `contrast_for`
  (Button, and `accent_vars` for Stepper, Tabs and the rest) share one rule,
  `contrast_value`; `contrast_for` writes the token with no fallback (#3020).
  An unknown Alert name used to fall back to blue; it now reads undefined
  tokens and paints no fill, as Button's does.

**One place names the family** (#3036): a component that turns a `color` name
into a variable goes through `color_utils`' `color_family`, or `fill_value` /
`shade_value` built on it, never a `format!("--rinch-color-{c}-…")` of its own.
`"primary"` has no `--rinch-color-primary-*`: its family is
`--rinch-primary-color`, and its fill is that variable itself (the theme's
primary shade, not shade 6).

**Every colour sets every variable** (review of #2960). Custom properties
inherit, so a variable one colour left unset came from the enclosing
component: a filled blue Alert inside a yellow one took the yellow's
`--rinch-alert-filled-text` (yellow-9), and a colourless Badge in a coloured
Badge's section took that badge's colour. Each Alert colour class and
`Alert::style_string` set all six, `-filled-text` included (the colour's
contrast token with a `white` fallback; yellow's is `yellow-9`);
`.rinch-badge` itself sets the primary defaults, and each `[data-color]` rule
and `Badge::style_string` set all four. A filled Alert with no colour class
(hand-written markup only) falls back to the primary fill and
`--rinch-primary-color-contrast`, as `.rinch-badge--filled` does (#3020). An app overrides one on the component (`.my-alert.rinch-alert`),
not on an ancestor. Pin:
`component_colors_2200.rs::a_nested_component_does_not_inherit_the_outer_ones_colours`.

`Alert` is `role="alert"` (Mantine's), set from `role` (empty is `"alert"`); a
quoted `"role":` root attribute still overrides it after render.
`Alert::title_section` and `Badge::{left,right}_section` are `SectionRenderer`s.
A Badge wraps its children in `.rinch-badge__label` only when it has a section.

`Progress` follows `<progress>`: no `value` and no `value_fn` is indeterminate
(`.rinch-progress--indeterminate`, no `aria-valuenow`, a 40% segment swept by
`transform` keyframes, so it needs no relayout per frame; it was a 0% bar).
One `apply` writes a state, called once for a static bar and from the one effect
when `value_fn` or `indeterminate_fn` is set, so `aria-valuenow` follows the
width (it was written once, #2204). The modifier class goes on and off with
`add_class`/`remove_class` (#717). `max` scales the width (`value * (100 /
max)`, exactly the value at the default 100) and is `aria-valuemax`. The width
transition is `var(--rinch-progress-transition, width 200ms ease)`, the one
Progress always had (Mantine animates width too); `none` makes it jump, as
`<progress>` does. Pins: `rinch-components/tests/it/alert_badge_progress_2200.rs`.

## The sortable slot (#3065)

`SortableList::slot` (off by default; Pimble turns it on) puts a box the size
of what is carried where a gap's drop lands. Off, `reflow` never calls
`slot_at`, so no class, property or generated box is written and no layout
changes. On, it is drawn by one `Slot { list, place }` per drag
(`rinch-components/src/sortable/slot.rs`; the boxes it is placed from,
`AxisBox`, are in `sortable/axis_box.rs`), always on the **list**, never on
an item: an item's `overflow: hidden` used to clip a slot hung outside the
item's box.

- `SlotPlace::At { x, y, w, h }`: the list's `::before`
  (`.rinch-sortable--slot`), `position: absolute` over the box written as
  `--rinch-sortable-slot-x/-y/-width/-height`, in the list's padding-box frame.
  It moves nothing. Used between items, and at the end of the source's own
  collapsed list (the source still takes its room there).
- `SlotPlace::End { size }`: the list's in-flow `::after`
  (`.rinch-sortable--slot-into`), `--rinch-sortable-slot-size` along the axis,
  so the list grows and a grid or wrapping row puts it where an appended item
  goes. Used at the end of any other list, an empty one included.

`slot_at` places `At` from the items' **laid-out** boxes, read with
`NodeHandle::layout_box_in(list)` (`DomLayout::layout_box_in`: the untransformed
border box in the container's padding-box frame; web sums
`offsetLeft/Top` up the `offsetParent` chain with each intermediate
`clientLeft/Top`, and desktop computes the same chain
(`rinch-dom/src/dom_impl/layout/offset.rs`), each step from Taffy's unrounded
layout rounded half up on its own as Chrome rounds `offsetLeft`; both `None`
unless the list is on the item's offsetParent chain, so the list must stay
positioned or otherwise a containing block for absolutes, the set the trait
doc lists as measured in Chrome 158 and Firefox 160). `bounding_rect` would
not do: on the web it includes the shift transforms. The flow direction comes
from the computed style (`runs_forward`, #3084; `pointer-drag-tooltips.md`), so
right-to-left and `*-reverse` rows work.
The rule: the box of the item after the gap, plus its collapse shift, at its
leading edge; if that falls before every line's start (a gap at a line break
in the source's own collapsed list, where the items before it slid back a
line), the item before the gap's shifted trailing edge plus the spacing
instead. Every shift is written **along the flow** (`reflow` negates it in a
backward list, `runs_forward`), so in a right-to-left or reversed row the
items make room toward the flow's end and none is drawn over the slot (#3065
review: they were shifted toward larger x there, over it); `slot_at` adds the
translate as written. The pointer's mapping to a place reads the same
direction. The spacing a gap opens by (`carried_extent`, `spacing_beside`) is
measured between the facing edges of the pressed item and a neighbour **on
its own line**: the next item, else the previous one, else (alone on its
line) the first two items sharing any line, else 0. Measured against the next
item in DOM order, a wrap or a grid took the distance across the line break
(#3065 review), and measured one way only it came out negative in a
right-to-left row. Pins: `crates/rinch/src/app/tests/sortable_slot_tests.rs`, each placement
checked as "the slot's painted box is where the dropped card then is" (column,
wrap, grid, RTL, clipping card, both ends, empty list, off by default), and
the spacing on the grabbed item's line (wrap, grid, alone on its line).

## The windowed Tree (`virtualize`)

`Tree { virtualize: true }` (with a `tree` state) puts only the rows near the
view in the document. Pimble's explorer, 1,041 open rows, was 40,654 elements
and 806 MB. 1,000 open rows in a 400px tree, laid out, go from 4,034
elements to 79 (`crates/rinch/src/app/tests/tree_virtual_tests.rs`); on the mock
document, which has no layout and so draws the unmeasured 30-row window,
from 4,031 to 156 (`crates/rinch-components/tests/it/tree_virtual.rs`).

- **Files.** `tree/window.rs` is the pure arithmetic: `Flat` (the visible rows
  pre-order, each with its path, depth, `aria-posinset`/`aria-setsize`; the
  order `Shape::visible` walks, pinned by a test), `span` (rows within
  `overscan` of the view), `reveal_scroll` (the "nearest" scroll) and
  `drawn_rows` (the span plus pinned rows). `tree/virtual_render.rs` is the
  DOM side (`VirtualState`, `render_windowed`, `reveal_row`, `note_data`).
  `tree/row.rs` is the row's content box, shared with the nested renderer
  (`render.rs`), so both draw identical rows.
- **Why its own scroll container.** The window must hear every scroll. A
  scroll handler on an ancestor would replace the app's (`data-onscroll` is
  one id per element), and `bounds_signal` refreshes on layout, not on
  scroll. So the `ul.rinch-tree` is `overflow-y: auto`
  (`.rinch-tree--virtual`) and owns its `data-onscroll`.
- **Why flat, absolutely placed rows.** Any subset of rows can then be drawn
  at the place the full list would give it (`top = index × row_height`
  inside `li.rinch-tree__window`, which is `rows × row_height` tall), with no
  spacer arithmetic and no parent `ul` to keep. A row's indent and guides
  come from its depth alone: every ancestor of a drawn row is expanded, so
  each ancestor's guide runs through it (one `.rinch-tree__guide` per level
  inside the row box).
- **Keyed by value, equal by `same_row` + depth.** A row that only moves up
  or down keeps its box; an effect per row moves its `top` and rewrites
  `aria-posinset`/`aria-setsize` when the `Flat` memo changes. A row whose
  depth changed (dropped into another parent) is drawn again.
- **Pinned rows.** The keyboard's Tab stop (the cursor row, or row 0) stays
  drawn wherever it is, so the roving tabindex and DOM focus survive a
  scroll; the drag source (`VirtualState::source`, set at `dragstart`,
  cleared in `end_drag`) stays drawn so its `dragend` fires.
- **Every scroll moves the window.** Any scroll that moves the tree fires its
  `onscroll`, a programmatic one too: an app's `set_scroll_top`, and the
  scroll into view Tab focus makes (desktop queues those events and fires
  them after the frame's layout; `focus-and-keyboard.md`, "Scroll into
  view"). Before that, Shift+Tab back to a tree wheeled away from its
  cursor row scrolled the row into view without telling the tree, and the
  view was blank but for the pinned row (review of #3209; pinned by
  `tabbing_back_to_a_tree_scrolled_away_from_its_cursor_draws_the_rows_around_it`).
- **Keyboard reveals** go through `reveal_row`: it computes the nearest
  scroll, calls `set_scroll_top` *and* sets the scroll signal itself, so the
  row is drawn before the reveal returns (the scroll's own event comes after
  the frame's layout), then flushes effects so the row exists before it is
  focused. From inside an effect the flush is a no-op, so `follow_focus`
  retries once in a `set_timeout(0)` (pinned by
  `a_cursor_the_app_moves_off_the_window_takes_the_keyboard_once_drawn`).
- **Where the rows start** (`VirtualState::origin`): the window's box in the
  tree's padding-box frame (`NodeHandle::layout_box_in`), which is where
  scroll offsets start; `.rinch-tree--virtual` is `position: relative` to be
  the window's offset parent. The window's parent-relative layout y would
  count the tree's border too.
- **Drop depth.** `drag.rs::level_px` measures one level's width from two
  drawn rows at different levels (the first root if drawn, else the
  lowest-index row at another level), since row 0 may not be drawn.
- **Limits.** Fixed row height only (`row_height`, default `DEFAULT_ROW_HEIGHT`
  = 41.7, pinned against a laid-out stock row by
  `the_stock_row_height_is_the_height_a_stock_row_lays_out_at`). A
  `row_height` below 1px or not finite is taken as the default
  (`window::usable_row_height`): rows of no height would all sit at the top
  and every row would count as in view.

## The Slider (#2185)

`crates/rinch-components/src/slider/`: `mod.rs` (props, classes, the label
formatter), `value.rs` (`SliderRange`: clamping, snapping, the key map; pure),
`render.rs` (the tree, the drag, the keys, the one effect).

- **The root is the Tab stop and the `role="slider"`**, not the thumb (Mantine
  puts it on the thumb). The press lands on `.rinch-slider__overlay`, a child
  of the root, so the press-focus rule (`focus-and-keyboard.md`, "Keyboard
  Focus") focuses the slider as Chrome focuses a range input on press. The
  focus ring is drawn on the thumb (`.rinch-slider:focus-visible
  .rinch-slider__thumb`).
- **One value signal.** `value_signal` when the app gives one (controlled: the
  slider never writes it), otherwise an internal `Signal` seeded from `value`.
  One effect writes the bar, the thumb, the label text, `aria-valuenow` /
  `aria-valuetext` and the marks' fill from it. The label used to be written
  once at render.
- **`onchange` reports changes, not frames.** `Emitter::change` compares with
  the value last reported (reset to the value on screen at each press and key),
  so a drag frame on the same step reports nothing. `onchange_end` fires from
  the drag's `on_end` **and** its `on_cancel`: a cancelled slider drag (a
  missed release the runtime heals, rinchmon #381; a pointer cancel) has
  already moved and reported the value, so not committing it would leave an
  app that persists on `onchange_end` out of step with the screen. The drag
  machinery itself is untouched.
- **Keys** are an element `onkeydown` on the root (step 3 of "The key handler
  order"), so the app's interceptor still hears them first. A bound key is
  consumed at the range's ends too (no page scroll), reporting nothing.
  Pinned through the runtime's own key path too (#3667): a Tab-focused slider
  takes the arrows through `handle_event`
  (`rinch/src/app/tests/slider_keys_3667_tests.rs`) and through a trusted Tab
  and trusted arrows in Chrome (`rinch-web/tests/slider_real_keys_3667.rs`, run
  by `run_real_keys.sh`), each with a focused plain box scrolling the page as
  the control.
- **Right to left (#3666).** In a slider whose computed `direction` is `rtl`
  the track runs from `max` on the left to `min` on the right, as Chrome draws
  a range input and Mantine its Slider: Left steps up and Right down (Up and
  Down do not flip; `SliderRange::keyed_in`), a press and a drag read the
  fraction from the right edge, the thumb is translated from the anchor's
  place at the wrapper's inline end (the column flex puts it at the left
  edge), the marks' `left` is mirrored, and the root's `rinch-slider--rtl`
  class grows the bar from the right (from the left when `inverted`). The
  direction comes from `NodeHandle::computed_rtl` (`DomLayout::computed_rtl`:
  rinch-dom's `ComputedStyle::direction_rtl`, rinch-web's
  `getComputedStyle`, the mock's nearest `dir` attribute). The drawing follows
  the root's `NodeHandle::computed_rtl_signal` (#3735), which the backends
  refresh with the bounds signals: desktop after each layout pass (a restyle
  that flips `direction` is one), the web in its bounds refresh (a DOM write
  such as a `dir`, class or `<style>` change, a window resize). It wakes only
  on a flip, so a value change, a drag frame or a layout that keeps the
  direction redraws nothing for it, and it sees a flip that moves nothing on
  screen (a zero-width track). Each key and press also reads
  `computed_rtl` afresh, so an input acts in the current direction even
  before the next refresh. CSS cannot do the drawing (rinch-dom has no
  `:dir()`, and a transform cannot depend on the direction), and the moving
  parts stay paint-only transforms. Desktop draws the first frame in the
  right direction (the refresh after the first layout settles in that frame);
  the web, in the frame after the slider is attached. Until #3735 the slider
  read the direction in an effect on the thumb anchor's `bounds_signal` (a
  flip moves the anchor to the other end), which missed a flip that moved
  nothing until the next input and read the direction on every value change.
  Not seen on the web: a flip only a CSSOM call makes (`insertRule`,
  `adoptedStyleSheets`), until the next DOM write or input.
- **The thumb's wrapper is not scrollable overflow** (the thumb itself, centred on
  the track's end at the maximum, still reaches half its width past it). It is as wide as the track (a
  percentage `translateX` is of its own width) and stands one width before
  the track's inline start, so the value moves its inline *end* edge along
  the track and it never reaches past the track's end. It used to start on
  the track, and at any value above the minimum a scroll container around
  the slider got a horizontal bar for it
  (`rinch/src/app/tests/slider_overflow_tests.rs`). What it covers before the
  track is overflow at the inline start, which nothing scrolls to; a slider
  whose direction is not its scroll container's still has it on the side that
  scrolls.
- **The label's visibility** is three classes: `--label-on-hover` gates the
  `:hover`, `:focus-visible` and `--dragging` rules, `--label-always-on`
  shows it always. The node exists only when one of the two props is on.
  Before #2185 the hover rule applied to every slider that had a label node.
- Not modelled: vertical sliders, `restrict_to_marks`, range (two-thumb)
  sliders.

Pins: `rinch-components/tests/it/slider_2185.rs`, the unit tests in
`slider/value.rs`, `rinch/src/app/tests/slider_keys_3667_tests.rs`,
`rinch/src/app/tests/slider_direction_3735_tests.rs`,
`rinch-web/tests/it/components/slider_rtl_3666.rs` (both engines) and
`rinch-web/tests/slider_real_keys_3667.rs` (Chrome, trusted keys).
