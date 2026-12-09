# Taffy over rinch's own storage (scope, 2026-12-07)

Status: **the port is complete (2026-12-08): stages 1 to 4 landed, one
stage per PR through `develop`, by Joe's decision (2026-12-07).** rinch-dom
keeps no `TaffyTree` and no Taffy id beside its own layout tree; what it
saved is in "Stage 4" below and in `docs/internals/memory.md`. The one
follow-up the port opens, `calc()` through `resolve_calc_value` in place of
`calc_layout.rs`'s second pass, is its own PR (see "Why"). Stage 0 found the memory saving
alone under this page's bar (see "Stage 0: what it measured"), but the port
was chosen for more than that: apps with tens or hundreds of thousands of
nodes, where Taffy's doubling slack and the remaining per-node bytes
matter; no second tree to keep in step; and proper `calc()`. This page says what it would take for
rinch-dom to stop using `taffy::TaffyTree` and instead implement Taffy's
low-level traits over its own nodes, what that saves, and in what order to do
it. It follows fix 5b in `docs/internals/memory.md` ("Taffy shares equal
styles"), which made equal styles share one allocation.

## Why

Layout needs, per node, a style to read and a box to write. After 5b, rinch
still keeps a second tree for Taffy:

- `NodeTree::taffy` (`crates/rinch-dom/src/node/tree.rs:75`), a slotmap of
  `NodeData` slots, 304 bytes each in rinch's build (`content_size` off): the
  `Style` pointer, the `Cache` (128 bytes inline; its measure entries grow on
  the heap, `cache.rs:221-230` in the fork) and **two** 76-byte `Layout`s
  (unrounded and rounded). The slotmap grows by doubling: on the 5,000-row
  probe it had 69,632 slots for 35,004 Taffy nodes.
- Taffy's own child lists, parent links and `NodeContext` map, beside rinch's
  own children and parent. The contexts are read and written through
  `get_node_context(_mut)` / `set_node_context` (`floats.rs:173`,
  `form_control.rs:186-216`, `text_query.rs:1059`, `dom_impl/content.rs:120`,
  …), and `set_node_context` also marks the node dirty.
- `NodeTree::taffy_map` (`HashMap<taffy::NodeId, RawNodeId>`, `tree.rs:77`),
  `Node::taffy_id` (`node_struct.rs:129`), and `IfcState::ifc_measure_leaves`.
- The rounded `Layout` is copied into `Node::layout` after layout
  (`read_layout_results`, `layout_engine/read_back.rs`), so it is held twice. But
  about 40 non-test sites still read it from Taffy (`taffy.layout(id)`, which
  returns the rounded copy since rinch leaves rounding on), several of them
  **in the middle of a layout**, before `Node::layout` is filled:
  `calc_layout.rs:417` between its two passes, `out_of_flow/place.rs:275`,
  `out_of_flow/mod.rs:428`, `static_position.rs` (3), `table_layout/captions.rs` (3),
  `list_marker.rs` (4), `webkit_box.rs:1501` and ~17 in `ifc/`; and after
  layout `paint/scrollbar/{extents,measure}.rs`, `node/painted.rs`,
  `dom_impl/layout/offset.rs`.

What has to persist between layouts is less (from the fork's algorithms,
`origin/rinch-patch`): the **`Cache`** (it is both the incremental-layout
store and the dirty flag), the **unrounded `Layout`** (a cache hit skips the
subtree, and `round_layout` re-rounds the whole tree from absolute positions,
so rounded values cannot stand in for it), and a **parent link** for dirty
propagation. The rounded layout need not be stored by Taffy, but every
reader above has to be repointed first: the mid-layout ones at rounded
values rinch writes after each compute (including atomic inline roots), the
later ones at `Node::layout`.

### Stage 0: what it measured

dhat at the peak of `mem-probe --nodes 5000` (45,000 DOM nodes, 35,004 Taffy
nodes; the table by structure is in `docs/internals/memory.md`, "What Taffy
holds per node"): Taffy and rinch's maps for it hold **33.69 MB, 962 bytes a
Taffy node, 749 a DOM node** (23% of the probe's 3,264). But much of that
stays after a port, and the slotmaps happened to be half empty (35,004 nodes
just past a doubling at 34,816), which flatters any change that removes them.
Compared like with like, per Taffy node:

| | today | after the port |
|---|---|---|
| node slot (304) + children slot (32) + parents slot (24) | 360 | cache 128 + unrounded layout 76 + layout parent 8 + style handle 8 = 220 |
| `NodeContext` map | 151 | ~80 (dense) to 151 (as now) |
| measure entries | 48 | 48 |
| `taffy_map` | 32 | 0 |
| child lists' heap | 16 | 0–16 (lists only for boxes whose layout children differ) |
| **used bytes** | **607** | **348–435** |
| spare capacity (on the arrays above) | 0–360 | 0–220 |

So the port saves 172–259 bytes a Taffy node with no spare capacity on either
side and 312–399 with today's worst case on both. With the side table indexed
by layout box (×0.78 Taffy nodes a DOM node; a table over every `RawNodeId`
would pay its columns for inline text too) and `Node::taffy_id`'s 8 bytes a
DOM node gone: **140–320 bytes a DOM node, about 200 (6%) typically.** The
`NodeContext` and `taffy_map` hash tables were also just past a growth step
(65,536 buckets for 35,004 entries) and are counted above as used, which
flatters the port slightly more. That is under the 300 this page set as the
bar for stages 1–4, which rewrite the IFC and out-of-flow structure code.

Most of that saving can be had without the port:

- **Slim `NodeContext`** (rinch only): the sparse map holds 151 bytes a Taffy
  node: about 80 bytes a bucket (5.28 MB over 65,536 buckets), the same for
  every variant, sized by `Text`'s `TextMeasure`, which copies the content and
  font parameters from the node. Boxing `Text`, or reading those from the
  rinch node, would take roughly half (`size_of` to be pinned first).
  *Done*: 16 bytes, read from the rinch node; 151 → 62 bytes a Taffy node
  (`memory.md`, "What Taffy holds per node").
- **Drop the stored rounded `Layout`** (fork plus rinch): 76 bytes a slot and
  its share of spare capacity, once the ~40 readers above are repointed. A
  contained change: no tree-shape or style work.
- **`taffy_map`**: rinch could keep its `RawNodeId` in the node context
  instead of a hash map (32 bytes a Taffy node). *Done*:
  `NodeTree::dom_node_of`.

Together those reach most of the port's saving at a fraction of its risk;
each is its own card. The port's other benefits (no second tree to keep in
step, proper `calc()`) stand on their own and could justify it later; this
page is the plan if they do.

Side benefit: `TaffyTree`'s `resolve_calc_value` is hard-coded to 0, so rinch
builds Taffy without its `calc` feature (#1260) and `calc_layout.rs` resolves
mixed `calc()` itself by rewriting styles between two passes (#278). A custom
tree implements `resolve_calc_value`, so with the `calc` feature back on those
rewrites and the second pass could go (its own PR after stage 4, judged on the perf
baselines).

## What makes it big

From mapping rinch-dom (file:line under `crates/rinch-dom/src/`):

1. **The layout tree is not the DOM tree**, and today its shape exists only as
   Taffy edges. Divergences: `display: contents` splicing
   (`layout_engine/display_contents.rs`, `sync_display_contents`); anonymous block boxes in `run_boxes`
   (`ifc/anon_box_create.rs:260-325`); inline content of an IFC detached, with the IFC root
   a leaf or a measure leaf at index 0 that has no rinch node
   (`ifc/setup.rs:425-475`, `node/payload.rs:153-178`); hoisted out-of-flow boxes
   (`layout_engine/taffy_children.rs`, `collect_taffy_contribution`); tables as grids with rows as `contents`;
   outside list markers; blank runs as `Display::None`; atomic inline roots laid
   out as separate roots (`ifc/atomic_root.rs:35`). `taffy.parent()` is used as the
   source of truth for some of these (#591).
2. **The Taffy `Style` is scratch state.** Of ~29 non-test `set_style` sites,
   ~8 are the cascade and creation writers and ~21 rewrite the style after the
   cascade: calc resolution (`calc_layout.rs:234-485`), table columns
   (`table_layout/{rebuild,borders,blank_runs}.rs`, 6), out-of-flow resolution
   (`out_of_flow/resolve.rs`, 2), floats (2), `display: contents`
   (`layout_engine/display_contents.rs`, `sync_display_contents`), the atomic-inline width pin and unpin
   (`ifc/split_inlines.rs:114` and the atomic-inline modules
   `ifc/inline_block_measure.rs` to `ifc/build_inline_layout.rs:36`, 9). The
   stored style is also the diff
   baseline (`style_resolution/taffy_sync/taffy_write.rs`).
3. **Borrowing.** The measure closure reads `tree.nodes` and mutates font and
   text caches; Taffy's trait object needs `&mut` for layouts and caches. Those
   have to live apart from the node slab (parallel arrays indexed by node), not
   in `Node`.
4. **Fork glue to re-create** (`taffy_tree.rs:386-681` in the fork is the
   template, ~300 lines): the dispatch on display (hidden, block with the
   `BlockContext`, flow-root, flex, grid, leaf), the cache bypass while floats
   are active (`Cache::clear_for_uncached_compute`), handing the
   `BlockContext` to the measure, `leaf_places_preceding_floats`, the table
   baseline cache, `mark_dirty`'s upward walk, `round_layout`. Nothing the fork
   adds is reachable only through `TaffyTree`; there is no blocker.
5. **Silent defaults.** The fork added style-trait methods with defaults
   (`ratio_height_is_content_floor`, block `float`/`clear`/`is_table`/
   `resolves_own_*`, grid `table_rows`/`proportional_column_sizing`/
   `fill_max_content`/`normal_aligns_as_start`/…). A view that forgets one
   compiles and lays out wrongly; some of `Style`'s versions hold logic
   (`resolves_own_width` → `is_auto_layout_table`). `GridContainerStyle::
   table_rows` returns a reference, so the `TableRows` must be stored.
6. **Tests.** ~190 references to the Taffy tree (`.taffy`, `taffy_map`,
   `taffy_id`, `taffy::`) across 28 integration test files (heaviest:
   `tests/it/tree_check_hook_tests.rs`,
   `tests/it/dom_lifecycle/{taffy_reachability,taffy_child_index}_tests.rs`,
   `tests/it/inline_formatting/ifc_out_of_flow_tests.rs`) and a few unit tests.
   `NodeTree::taffy`, `taffy_map` and `taffy_id` are `pub` but no other crate
   uses them.

## Plan

Each stage is its own PR into `develop`, with layout unchanged: the layout
tests, `RINCH_TREE_CHECK` and the perf counter baselines stay exact.

**Stage 0: measure.** Done (2026-12-07, "Stage 0: what it measured"
above): the probe prints `taffy_nodes`, and the dhat table is in `memory.md`. (Dropping only the rounded
`Layout` in the fork is not a cheap first step: its ~40 readers, many
mid-layout, would need repointing first. It falls out of stage 3, where every
reader moves anyway.)

**Stage 1: an explicit layout tree in rinch.** Add rinch-owned layout-child
lists and a layout parent per box (a side table indexed by `RawNodeId`, with
entries for measure leaves and anonymous boxes, which become rinch boxes).
Every structure edit that touches Taffy edges updates both; node contexts
move into the side table too. A tree-check
validator asserts the two trees agree after every layout. No behaviour
change; this moves the source of truth for the shape into rinch.

*Done* (`crates/rinch-dom/src/node/layout_tree/`). `NodeTree::taffy` is a
`LayoutTree`: Taffy's tree plus `LayoutBoxes`, one entry a box (its Taffy
node, layout parent, layout children and `NodeContext`), node boxes by node
slot and measure leaves by their IFC root. A box is named by a
`LayoutBoxId`: a node's id, or for a measure leaf its root's id with bit 63
set (a root has at most one leaf). Anonymous block boxes were already rinch
nodes, so their boxes are node boxes. `LayoutTree` gives Taffy out only as
`&TaffyTree` (no `DerefMut`), so every edge edit goes through one of its
methods (`new_box`, `add_child`, `insert_child_at_index`, `set_children`,
`remove_child`, `remove`), which makes it on both trees, Taffy's quirks
included (`add_child` leaves the child listed by its old parent). That covers
every divergence listed under "What makes it big" without a per-site
mirror: the `display: contents` splice, anonymous boxes, IFC detach and
measure leaves, hoisted out-of-flow boxes, tables, list markers, blank runs
and atomic inline roots all edit edges through those methods. The shape
reads (`parent`, `children`, `child_count`, `child_at_index`) are answered
from rinch's side; the same names on Taffy are shadowed, so the #591-style
readers of `taffy.parent()` now read rinch's tree. Each Taffy node's context
is its `LayoutBoxId` (8 bytes where the `NodeContext` was 16), the way back
from a Taffy id to its box (since stage 3, an index on rinch's side, and
Taffy's nodes carry no context); the measure functions get the box's
`NodeContext` from the side table. `NodeTree::layout_tree_violations`
(lines `L count`, `L context`, `L children`, `L parent`, `L names`,
`L freed`, `L taffy_id`, `L leaf`) is part of `tree_check_verdict`, so
`RINCH_TREE_CHECK=1` fails on any disagreement after every layout. Cost:
see `memory.md`, "The layout tree beside Taffy" (stage 4 pays it back).

Left for stage 2 and later (both gone in stage 4 part 2, with `L taffy_id`
and `L leaf`): `Node::taffy_id` and
`IfcState::ifc_measure_leaves` still name Taffy nodes beside the side table
(the check ties them to it); each `NodeContext` still names its node, which
the box id now also says; child lists are kept for every box, not only for
boxes whose layout children differ from their DOM children.

**Stage 2: styles without scratch.** Move each post-cascade rewrite of the
Taffy style into an explicit per-box override (resolved calcs, table column
widths, out-of-flow insets, the atomic width pin), so the Taffy style is a
pure function of `ComputedStyle` plus overrides. Still stored in `TaffyTree`;
a tree check asserts stored == recomputed.

*Done* (`crates/rinch-dom/src/node/layout_tree/overrides.rs`, `styles.rs`;
`style_resolution/taffy_base.rs`, `style_check.rs`; the mechanism is
described in `docs/internals/layout-and-style-invalidation.md`, "A box's
Taffy style: base and overrides"). `LayoutTree` has no plain `set_style`
any more. Each write is a **base** write (`set_base_style`, or the cascade's
`sync_composed_taffy_style`, which composes the base with the out-of-flow
bake), an **override** of some fields (`override_style`, recorded per field,
last write wins, with its source: out-of-flow, calc, inset, table border,
display, contain), or a **pin** an atomic inline's measure puts back before
it returns (`set_pinned_style` / `restore_pinned_style`). The base is a
function of the box's kind and its node (`base_taffy_style`). A table's
column widths turned out to be base, not an override: `taffy_style_from_computed`
already applies the table's records, and a rebuild writes them over the
stored style (`restyle_over_base`). `RinchDocument::taffy_style_violations`
(`S style` lines) is part of `tree_check_verdict`, so `RINCH_TREE_CHECK=1`
fails on any stored style that is not its base with its overrides after a
layout. Boxes of detached subtrees are skipped, since no cascade visits
them. The check found one stale style, now fixed: a failed `<img>` whose
reload decoded kept its failure's style and stayed stretched in a grid.
Layout and the perf baselines are unchanged.

Left for stage 3: the style is still stored in full in `TaffyTree`, with
the overrides in a map beside it (`LayoutTree::overrides`). A trait
implementation can serve the base as a borrowed view and the overrides on
top, rather than storing both. Pins still write the stored style for the
length of a measure. The trait implementation can hand the pinned width
to the compute instead. The stage 1 leftovers above still stand.

**Stage 3: the trait implementation.** Implement `TraversePartialTree`,
`LayoutPartialTree`, `CacheTree`, `RoundTree` and the block/flex/grid
container traits over the side table, with the `Cache` and unrounded `Layout`
in parallel arrays and style traits as borrowed views; repoint the ~40
readers of the rounded layout (above) at rinch's own rounded storage, written
after each compute (every defaulted fork
method overridden on purpose, each with a test that fails if the default
returns). Port the fork glue listed above. Run it
**beside** `TaffyTree` under `RINCH_TREE_CHECK`, asserting identical unrounded
and rounded layouts on every test, then switch `run_taffy` and
`compute_atomic_inline_root` to it.

*Done* (`crates/rinch-dom/src/node/layout_tree/view.rs`, `results.rs`).
`LayoutView` implements `TraversePartialTree`, `TraverseTree`,
`LayoutPartialTree`, `CacheTree` and the block, flex and grid container
traits over `LayoutBoxes`: a box is named to Taffy's algorithms by its
`LayoutBoxId`'s bits, so finding it is an index into the slot table, and the
measure is still handed the box's `TaffyTree` node, which is what rinch's
measures compare against `Node::taffy_id`. Each box's `Cache`, unrounded
`Layout` and parent rounding origin (`BoxLayoutState`, 216 bytes) live in the
box's own entry, so each read the algorithms make of a box is one lookup; the
slot holds the entry boxed (280 bytes a box, 8 a slot), so a slot with no box
still pays only a pointer. A first version kept the states in a dense table
beside the slots, an index a slot, and found a box from a Taffy id through
Taffy's node context, a `SparseSecondaryMap` (SipHash) under `std`: the Perf
job measured +4 to +7.5% instructions on ten benchmarks, a second lookup on
every cache and layout access and a hash on every read by Taffy id. The way
back from a Taffy id is now an index on rinch's side
(`LayoutBoxes::box_of_taffy`, 8 bytes a Taffy slot), and Taffy's nodes carry
no context. The
rounded layout is not stored: as in the fork's `TaffyTree` since 5d, it is
computed when read from the unrounded layout and the parent's rounding origin,
recorded down the subtree after each compute. Styles are lent from
`TaffyTree`'s storage as `&Style`, the very view `TaffyTree`'s own
`TaffyView` hands the algorithms, so every defaulted method of the fork's
*style* traits answers as before. Of the *tree* traits' defaulted methods,
the four `TaffyView` overrides are overridden, each with a test that fails if
the default returns (`view_tests.rs`): the table baseline cache,
`leaf_places_preceding_floats`, `compute_block_child_layout` (with the cache
bypass beside floats) and `resolve_calc_value` (`0.0`, as rinch builds Taffy
without `calc`; it is never called). Every edit that dirties a Taffy node
dirties its box through the same upward walk (`LayoutBoxes::mark_dirty`).
`run_taffy` and `compute_atomic_inline_root` lay out through it
(`LayoutTree::compute_layout_with_block_measure`). The layout reads
(`layout`, `unrounded_layout`, `dirty`) are shadowed on `LayoutTree`, as the
shape reads were in stage 1, so all of their readers read rinch's state,
mid-layout ones included (the state is written by each compute, an atomic
inline root's too); the per-node readers (`read_back.rs`, paint's content
insets, the scroller extents, `painted::unrounded_rect`) read by node id
(`LayoutTree::node_layout`), without the lookup through Taffy's ids.

*Changed from the plan:* the view is **not** run beside `TaffyTree` on every
layout under `RINCH_TREE_CHECK`. A compute's measures are not pure: they bump
the perf counters the baselines pin exactly, fill the IFC measure cache and
the text-layout and atomic-inline caches, set `containing_block_height_definite`
on nodes, and place floats through the `BlockContext`. A second compute per
layout would change what it checks, and replaying the first one's measure
results cannot reproduce the floats they placed. The parity is shown instead
by (1) a differential test, `the_view_lays_random_trees_out_as_taffy_tree_did`,
which lays random trees (block, flex, grid, flow-root and hidden boxes,
floats, clears, absolute boxes, measured leaves, fractional sizes) out both
ways with a pure measure, through random edits (styles, contexts, moves,
`mark_dirty`), and asserts the same measure calls in the same order, the same
rounded and unrounded layouts, and the same dirty flags after every edit
(dropping a dirty mark or the float cache bypass fails it); and (2) the whole
suite under `RINCH_TREE_CHECK=1` with layouts and the perf counter baselines
exact, which count measure calls and cache hits, so a cache that diverged
would move them. `TaffyTree`'s own layout compute is kept only for that test
(`compute_layout_with_taffy_tree`).

Left for stage 4: `TaffyTree` still stores the styles, the shape and, unused,
its own layout slots and caches, so until it goes each box pays for layout
state twice (`mem-probe --nodes`: +211 to +327 bytes a DOM node, see
`memory.md`, "Layout state in the layout tree"); pins still write the stored style for the length of a measure;
the remaining readers still name boxes by `Node::taffy_id` (stage 4 part 2
removed it).

**Stage 4: remove `TaffyTree`.** Delete `NodeTree::taffy`, `taffy_map`,
`taffy_id` and `ifc_measure_leaves`'s Taffy ids; port the
test references to the side table; measure before → after, and update
`memory.md` (row 5b) and `dependencies.md` ("Taffy Fork").

*Status, part 1 (PR #3237):* rinch-dom keeps no `TaffyTree` and builds
Taffy without `taffy_tree`. Each box holds its style (`stored_style.rs`, the
fork's fix 5b moved into rinch), a box's `taffy::NodeId` is its
`LayoutBoxId` bits (`view_node`), and the pins write the box's own stored
style. `TaffyError` gave way to `LayoutError`. The differential guarantee is
kept by a test-only oracle (`layout_tree/oracle.rs`, `Mirrored`): every edit
of the random test, overrides and pins included, goes to the layout tree and
to a `TaffyTree` alike, and both lay the trees out (the dev-dependency keeps
`taffy_tree` for it alone). `LayoutBoxes` trims its vacant tail like
`NodeSlab` (#3233). Memory: `memory.md`, "No `TaffyTree`" (297 to 469 bytes a
DOM node laid out).

*Status, part 2 (PR PR_NUMBER):* no Taffy id is kept beside the layout tree.
`Node::taffy_id` (16 bytes a node, always the node's own id since part 1) is
gone: a node's box is named by the node's id, and whether it has one is
whether the tree holds it (`LayoutTree::taffy_of_node`, an index into the
slot table). `IfcState::ifc_measure_leaves` is gone too: a measure leaf is
named by its root (`LayoutBoxId::measure_leaf`), and the layout tree's own
leaf table answers which roots have one (`LayoutTree::measure_leaf_of`,
`measure_leaf_roots`). With nothing beside the tree to disagree with it,
the check's `L taffy_id` and `L leaf` lines went; `L freed` now also names
a measure leaf whose IFC root is freed. `size_of::<Node>()` is 672 bytes in
a release build (688 before), 680 in a debug one (696). Memory:
`memory.md`, "No Taffy ids beside the layout tree".

## Risks

- Stages 1–2 touch the IFC and out-of-flow structure code, the most
  intricate code in rinch-dom (the `ifc/` module is about 15,200 lines
  over 45 files). The dual-tree checks are what make it safe; they must
  run in CI (`RINCH_TREE_CHECK=1`) for the whole transition.
- Performance: the trait implementation must not add lookups to the hot path;
  the perf baselines and the `Perf` job judge it.
- Stage 0 put the saving at about 200 bytes a DOM node, under the 300 bar:
  the port is not worth its risk for memory alone, and was chosen for the
  reasons in the status line.
