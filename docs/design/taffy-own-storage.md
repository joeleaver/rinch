# Taffy over rinch's own storage (scope, 2026-12-07)

Status: **scoped, not started.** This page says what it would take for
rinch-dom to stop using `taffy::TaffyTree` and instead implement Taffy's
low-level traits over its own nodes, what that saves, and in what order to do
it. It follows fix 5b in `docs/internals/memory.md` ("Taffy shares equal
styles"), which made equal styles share one allocation.

## Why

Layout needs, per node, a style to read and a box to write. After 5b, rinch
still keeps a second tree for Taffy:

- `NodeTree::taffy` (`crates/rinch-dom/src/node/tree.rs:75`), a slotmap of
  `NodeData` slots, 344 bytes each: the `Style` pointer, the `Cache` (144
  bytes inline; its measure entries grow on the heap, `cache.rs:221-230` in
  the fork) and **two** 92-byte `Layout`s (unrounded and rounded). The slotmap grows by
  doubling, so on the 45,000-node probe it had 65,536 slots (23.9 MiB in dhat).
- Taffy's own child lists, parent links and `NodeContext` map, beside rinch's
  own children and parent. The contexts are read and written through
  `get_node_context(_mut)` / `set_node_context` (`floats.rs:173`,
  `form_control.rs:186-216`, `text_query.rs:1059`, `dom_impl/content.rs:120`,
  …), and `set_node_context` also marks the node dirty.
- `NodeTree::taffy_map` (`HashMap<taffy::NodeId, RawNodeId>`, `tree.rs:77`),
  `Node::taffy_id` (`node_struct.rs:129`), and `IfcState::ifc_measure_leaves`.
- The rounded `Layout` is copied into `Node::layout` after layout
  (`read_layout_results`, `layout_engine.rs:1862`), so it is held twice. But
  about 40 non-test sites still read it from Taffy (`taffy.layout(id)`, which
  returns the rounded copy since rinch leaves rounding on), several of them
  **in the middle of a layout**, before `Node::layout` is filled:
  `calc_layout.rs:417` between its two passes, `out_of_flow/place.rs:275`,
  `out_of_flow/mod.rs:428`, `static_position.rs` (3), `table_layout.rs` (3),
  `list_marker.rs` (4), `webkit_box.rs:1501` and ~17 in `ifc.rs`; and after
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

### What it would save (estimate, to be measured in stage 0)

| Held today, per node | After the port |
|---|---|
| rounded `Layout`, 92 B (plus its share of the slotmap's spare capacity) | gone, once its ~40 readers are repointed (rounded into rinch's own storage) |
| `Style` pointer, 8 B; shared `Style` | gone: styles are views over `ComputedStyle` |
| slotmap slot overhead and doubling | the cache and unrounded layout live in rinch's arrays |
| Taffy children/parents/context maps, `taffy_map`, `taffy_id` | gone; one set of layout-child lists |

Rough total: **300–450 bytes a node** of the ~3,240 the 1,000-row probe
holds now (10–14%), plus the CPU of keeping two trees in step (hash lookups,
`set_style` diffs). The exact figure for the maps is not measured yet; stage 0
measures it before anything is committed to.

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
   (`layout_engine.rs:2400-2490`); anonymous block boxes in `run_boxes`
   (`ifc.rs:7150-7215`); inline content of an IFC detached, with the IFC root
   a leaf or a measure leaf at index 0 that has no rinch node
   (`ifc.rs:8280-8330`, `node/payload.rs:153-178`); hoisted out-of-flow boxes
   (`layout_engine.rs:3375-3420`); tables as grids with rows as `contents`;
   outside list markers; blank runs as `Display::None`; atomic inline roots laid
   out as separate roots (`ifc.rs:10330`). `taffy.parent()` is used as the
   source of truth for some of these (#591).
2. **The Taffy `Style` is scratch state.** Of ~29 non-test `set_style` sites,
   ~8 are the cascade and creation writers and ~21 rewrite the style after the
   cascade: calc resolution (`calc_layout.rs:234-485`), table columns
   (`table_layout.rs:1249-1800`, 6), out-of-flow resolution
   (`out_of_flow/resolve.rs`, 2), floats (2), `display: contents`
   (`layout_engine.rs:2522`), the atomic-inline width pin and unpin
   (`ifc.rs:7758` and `10806-12202`, 9). The stored style is also the diff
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

**Stage 0: measure.** Measure what the maps beside the slot hold (dhat on
`mem-probe --nodes 5000`, by allocation site), and the `Cache`'s real heap
share. Then decide on stages 1–4 with the numbers. (Dropping only the rounded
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

**Stage 2: styles without scratch.** Move each post-cascade rewrite of the
Taffy style into an explicit per-box override (resolved calcs, table column
widths, out-of-flow insets, the atomic width pin), so the Taffy style is a
pure function of `ComputedStyle` plus overrides. Still stored in `TaffyTree`;
a tree check asserts stored == recomputed.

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

**Stage 4: remove `TaffyTree`.** Delete `NodeTree::taffy`, `taffy_map`,
`taffy_id` and `ifc_measure_leaves`'s Taffy ids; port the
test references to the side table; measure before → after, and update
`memory.md` (row 5b) and `dependencies.md` ("Taffy Fork").

## Risks

- Stages 1–2 touch the IFC and out-of-flow structure code, the most
  intricate code in rinch-dom (`ifc.rs` is 14,969 lines). The dual-tree checks
  are what make it safe; they must run in CI (`RINCH_TREE_CHECK=1`) for the
  whole transition.
- Performance: the trait implementation must not add lookups to the hot path;
  the perf baselines and the `Perf` job judge it.
- If stage 0's measurements put the remaining saving well under 300 bytes a
  node, stages 1–4 are not worth their risk for memory alone.
