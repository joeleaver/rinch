# Fine-grained reactive rendering: node lifetime, styles across detach, animations

Read this page when your task touches: remove/discard, scope ownership, cache scopes, execution order, transitions/animations on detach and hide, transform interpolation.

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## Fine-Grained Reactive Rendering

Rinch uses fine-grained reactive rendering for surgical DOM updates. Instead of regenerating HTML on every signal change, reactive expressions become Effects that update specific DOM nodes.

### Architecture

```
Signal.set() → Effect runs → NodeHandle.set_text() → Minimal re-layout
```

**Key principle:** `app()` runs once to build the DOM. Effects handle all reactive updates surgically.

### Key Components

| Component | Location | Purpose |
|-----------|----------|---------|
| `NodeHandle` | `rinch-core/src/dom/` | Stable reference to a DOM node for surgical updates |
| `RenderScope` | `rinch-core/src/dom/` | Context for building DOM trees with effect tracking |
| `DomDocument` | `rinch-core/src/dom/traits/` | Trait abstracting DOM operations: the five supertraits `DomTree`, `DomContent`, `DomFocus`, `DomLayout`, `DomScroll` |
| `RinchDocument` | `rinch-dom/src/lib.rs` | DOM implementation using Taffy + Parley + Vello |
| `rsx!` | `rinch-macros/src/lib.rs` | Macro generating DOM construction code |

**`DomDocument` is five supertraits** (#2999). It declares no methods: each
lives in the supertrait for its responsibility, one file each under
`rinch-core/src/dom/traits/` (`tree.rs`, `content.rs`, `focus.rs`,
`layout.rs`, `scroll.rs`), and a blanket impl makes any type that implements
all five a `DomDocument`. The implementors follow the same seams, one `impl`
per supertrait in one file each: `rinch-core/src/dom/mock/`,
`rinch-dom/src/dom_impl/` (where `create.rs`, `attach.rs`, `inline_style.rs`
and `window_rects.rs` hold the helpers those impls call) and
`rinch-web/src/web_document/`. A new method goes in the supertrait whose file
names its responsibility, and in the matching impl file of each backend.
`dyn DomDocument` and `D: DomDocument` reach every method without imports; a
call on a concrete document, or by path, imports the supertrait
(`docs/src/architecture/render-scope.md`, "Naming the trait").

### Taking a node out: `remove()` vs `discard()`

**`NodeHandle::remove()` is a detach, on every backend** (issue #719). The node
and its whole subtree keep their identity: append the handle again and the
subtree comes back exactly as it was, and you may read, style or restructure it
while it is out. `replace_with()` leaves the node it displaced in the same
state. That post-condition is what a reactive branch re-showing a **captured**
handle rests on — `rsx!`'s `if cond { {panel} }` desugars to `show_dom` with a
branch closure returning that same `NodeHandle` every toggle, and `match` arms
and a memoised `for` row are the same shape.

**`NodeHandle::discard()` says the caller is finished with the subtree for
good.** Treat a discarded handle as dead — build a fresh node rather than
re-attaching one — because a backend is then free to drop its bookkeeping and
make every operation on it a silent no-op. `rinch-web` and the test
`MockDomDocument` both do, so re-attaching a discarded node fails `cargo test`
as well as a browser.

**The contract is one-sided on purpose.** A `discard()` is *at least* a
`remove()` and may be much more; you may not rely on it being less. Since #723
every backend retires a discarded node: `rinch-dom` frees it and its subtree
(slab slots, Taffy nodes, every table keyed by its id), `rinch-web` drops it
from its node maps, and `MockDomDocument` forgets it. Before #723 `rinch-dom`'s
discard was exactly a `remove()`, and code that leaned on that was the #719
mistake one verb along: right on desktop, dead on web.

**A discarded id is never re-issued** on any backend, so a stale handle names
nothing rather than somebody else: `rinch-web`'s counter is a monotonic
`fetch_add` with no free list, and `rinch-dom` reuses a freed **slot** under a
new **generation** (below), on every route that frees (`discard`,
`set_inner_html`, pseudo-element pruning). Until #723 those last two reused the
slot at generation 0, which was #304's recycled-slot hazard (measured:
`NodeId(4)` handed to a second node, and a handle to the old `<p>` writing onto
the new `<em>`).

### Node ids: a slot and a generation (#723)

`NodeId` is a `u64` on every target, wasm32 included: the **slot index** in the
low 32 bits and the slot's **generation** in the high 32 (`NodeId::new(index,
generation)`, `NodeId::index()`, `NodeId::generation()`). The tuple field stays
public and holds the packed bits, so `NodeId(4)` is slot 4 at generation 0 —
which is what every id of a slot never freed is, and why test literals, the
debug server's wire ids, DevTools and `Debug` (`NodeId(4)`) read exactly as
they did when the field was a `usize`. The generation wraps at 21 bits (see
"Wire ids stay below 2^53" below). A non-zero generation prints as `NodeId(4@g1)`. Build an id from
a `usize` slot with `NodeId::from_index`; never use `.0` as an index.

Inside `rinch-dom` a `RawNodeId` is the same `u64` (`NodeId(raw)` and `id.0`
convert for free), and `NodeTree::nodes` is a `node_slab::NodeSlab`, not a bare
`slab::Slab`. It has **two lookups, and each site says which it is using**:

- **Checked** — `get` / `get_mut` / `contains` (and `NodeTree::get`): compares
  the id against the stored node's own `Node::id` and answers `None`/`false` for
  a vacant slot **or a slot holding another generation**. Every id that comes
  from **outside the tree** uses it: a `DomDocument` or `NodeHandle` argument, an
  app-held handle, an event target, a side table or cache keyed by node id that
  can outlive a node (`dirty_nodes`, the scroll-lock roots, the hover/focus
  state, `abs_chain_marked`, …).
- **Internal** — `get_live` / `get_live_mut` and indexing (`nodes[id]`): for ids
  the tree handed itself during a walk — a node's `children`/`parent`, a layout,
  paint or hit-test traversal, a list rebuilt by this pass. A release build looks
  only at the slot; a debug build asserts the generation (indexing panics with a
  message naming the slot and both generations), so a misuse fails the tests.
  The compare is why: checked everywhere, it cost 4–7% on the hit-test and
  relayout benchmarks.

When unsure, a site keeps the checked lookup. A `pub(crate)` helper reached only
from walks and from verbs that already checked their argument takes the
internal one; a public helper an app can call with its own id (the paint and
scrollbar queries, `RinchDocument::box_tree_*` are the walk helpers excepted)
stays checked. The paint geometry queries
(`paint::compute_absolute_position_and_transform` and the `painted_border_box`
/ `point_in_painted_box` / `point_from_painted_box` / `rect_from_painted_box`
family) check the caller's id once at the entry and walk the ancestors
unchecked: a stale id answers the origin with the identity transform (an empty
box, `None` from `point_in_painted_box`), never the slot's live node — pinned by
`crates/rinch-dom/tests/it/paint_and_effects/stale_node_id_paint_tests.rs`. The debug assert in
`get_live`/`get_live_mut` is pinned by `node_slab`'s
`get_live_*_with_a_stale_generation_panics_in_debug` tests. A table indexed by slot (the hit-test cache's extents) takes
`node_slab::slot_of(id)`. The browser backend's ids are its monotonic counter
in the same `u64`.

The `DomDocument` verbs on `RinchDocument` resolve the id they are handed with
the fallible lookup before touching the tree, so an id that names no node is a
no-op (a read answers `None`/empty), as it is on `rinch-web` and
`MockDomDocument` — before #723 a vacant slot panicked in the slab's `Index`.
Ids the tree hands itself (a node's `parent`/`children`, a layout walk) are
indexed directly: they are live by construction.

`remove_child(p, c)` where `c` is not `p`'s child changes nothing on any
backend, as a browser's `removeChild` does (#3995). `rinch-dom` used to clear
`c`'s parent while the real one still listed it, and the next insertion listed
`c` twice.

**Freeing (PR 2 of #723).** `RinchDocument::discard_node` detaches the node
as `remove_node` does and then frees it and its subtree through
`NodeTree::remove_subtree`, the one route that frees nodes (`set_inner_html`
and the pseudo-element pruning take it too, through
`RinchDocument::free_subtree`, which also drops the style snapshots). Each
freed slot's generation moves on (`NodeSlab::remove`), so the next node in the
slot gets an id no handle holds: a stale handle's verbs are no-ops and its
reads answer nothing, as on `rinch-web` and `MockDomDocument`, and
`is_retired` answers `true`. A 1000-row keyed `for` churned 100 times keeps the
slab at 3005 entries and the Taffy tree at 3004 nodes (303005 and 303004
before), pinned by `crates/rinch-dom/tests/it/dom_lifecycle/discard_reclaims_tests.rs`.

What every free does, because the tree's unchecked readers lean on it:

- **It drops the hit cache.** `hit_testing`'s stacking-root probe reads the
  cached paint order's ids with `get_live`.
- **It removes the Taffy node** (with its context; `set_inner_html`
  leaked one Taffy node per freed node until then), the IFC measure leaf of a
  freed root, and the container's anonymous block boxes (`run_boxes`), which
  no `children` list names.
- **It forgets the freed ids in every table keyed by node id**: the
  hashed ones (`dirty_nodes`, `painted_bars`, `active_transitions`,
  `active_animations`, the IFC and atomic-inline registries and caches, …)
  per id, the hover/focus/active state, and the lists (`floats`, `tables`, `scroll_lock_roots`, `anonymous_block_boxes`,
  `outside_markers`, the scroll requests, …) once per call.
- **Except four frame-scoped lists**, `paint_dirty_nodes`,
  `bar_check_parents`, `ifc_seeds` and `styled_unrendered`. Every insertion
  and removal pushes to them, so they grow with the churn between two frames,
  and pruning them on each free made discarding a long list quadratic. They
  are drained by the next frame and read only through checked lookups
  (`compute_damage_impl`, `consume_paint_dirty`, `bar_watch_scrollers`,
  `compute_ifc_scope`, the `styled_unrendered` drain); a new reader of one
  must be checked too.
- **Nor the two style lists**, `style_roots` and `style_dirty_nodes` (#2627).
  A structural selector pushes a root per sibling it invalidates, so
  discarding N of 2N rows one call at a time under `li:nth-child(odd)`
  scanned about 2N roots per call. Their drains (`resolve_styles_inner`
  through `depth_if_connected`, `apply_stylo_styles_to_taffy`) look ids up
  with the generation-checked `NodeSlab::get`, so a freed id is skipped even
  after a new node has taken its slot (`discard_churn_tests`).
  `Invalidation::free_prune_steps` counts what the prune still scans.

**Taking many children out costs each the same** (#3045), from either end.
`Node::children` and the layout boxes' lists are a `ChildList`: a slice, as
long as a `Vec`, that may start past the front of its buffer, so a child
leaves either end without moving the rest. `LastRemoved` looks for the next
child beside where the last one left the same list, so rows dropped in list
order, or its reverse, are not searched for. Whether a layout list holds a
child is asked of the child (`taffy.parent`), never by copying the list. What
stays proportional to the list is a child leaving its middle, which moves the
ids on its shorter side, and rows dropped in no order, which are searched
for. An anonymous block box's `run_members` and a kept scroll walk's list of
transformed boxes work the same way (#3995), and a removal hands the index it
found to the `:has()` hook, which used to look the child up again
(`note_relative_removal`). `testing::child_removal_steps` counts all four lists.

**Wire ids stay below 2^53.** The debug protocol and the MCP server carry ids
as JSON integers, and a JavaScript client (the MCP host among them) parses
them as `f64`, exact only to 2^53. So the generation wraps at 21 bits
(`node_slab::GENERATION_BITS`): 32 index bits plus 21 generation bits fit an
`f64` exactly, no client changes, and `rinch-web`'s `__nid` expando stores the
id as an `f64`. The alternative, ids on the wire as strings, was exact but a
protocol change for every MCP tool and rinch-test. The price of the wrap is
that a handle kept across exactly 2^21 (about two million) reuses of its one
slot names the slot's occupant again; every other stale handle names nothing.

### Who picks the verb: **scope ownership**, not a judgement call

The four marker-based reactive helpers — `show_dom`, `match_dom`,
`reactive_component_dom`, and `for_each_dom_typed` / `virtual_list` rows —
cannot know whether a subtree will be wanted again, so they do not guess. Each
runs its user closure inside its own `RenderScope`, and **a node that scope
minted is the helper's to discard; a node the closure was handed is the
caller's, and is only detached**. That is the rule #141 PR4 gave signals and
effects (`RenderScope::created`), applied to nodes.

It falls out of that, with no special cases:

| shape | verb | why |
|---|---|---|
| `if open { p { "hi" } }` — fresh markup | `discard` | the branch built it; nothing can show it again |
| `if open { {panel} }` — a captured handle (the #654 shape) | `remove` | the closure was handed it; the next show puts it back |
| a `render_fn`, branch closure or `for` view that **memoises a subtree built outside it** | `remove` | same reason: the closure was handed the node, so it is the caller's |
| a `for` view that builds a row once **with `s.build_cached(..)`** (or through `s.cache_scope()`) and caches it (#733, #1454) | `remove` | the row's scope did not mint it; the cache scope has no parent |
| a `for` view that builds a row once **through the row's own scope** and caches it | `discard` — the row is lost on web; counted, and a `tracing` warning emitted, wherever it is inserted again (#1456) | the row's scope minted it |
| a nested `for`'s rows inside a discarded branch | reclaimed | the discard is recursive, and nothing outside minted them either |
| `if open { div { {panel} } }` — a captured handle *inside* branch-built markup | `remove` for `panel`, `discard` for the `div` | the walk below takes `panel` out before the recursive discard reaches it (#732) |

**A root is asked `created`; everything under a root the helper discards is
asked whether the branch's render built it (#732).** "Built it" is scope
ancestry, not `created` (a `for` row, a nested branch, a component re-render or
a late patch is minted by a scope of its own) and not id order (code that merely
runs during the render is not the render's). Every `RenderScope` has a
`ScopeId` and a parent fixed at construction (`RenderScope::with_parent(doc,
node, Some(scope.id()))`); every node it mints is recorded against its id; a
node is owned when the chain from its minting scope reaches the branch's scope.
The four helpers, `virtual_list`'s rows and spacers and rinch-components'
`late_children` patches (`List::icon`, `Stepper`, `RadioGroup`) all pass the
scope they were called from, captured once, so content built later by an effect
or an observer still chains back. **`RenderScope::new` has no parent**, and is
not defaulted from whatever is rendering: nodes a parentless scope mints inside a
branch are nobody's, and a hide only detaches them — a leak, never a loss (until
that scope drops, which discards what is still detached, #1508). Any
code that builds nodes on another scope's behalf must use `with_parent`; content
meant to outlive a branch (a cache) must not name the branch's scope, or the
hide discards it under the cache. **A node with no record at all** — minted by
raw backend access: the editor view's blocks, `parse_html` — belongs to whatever
owned node it sits under and is discarded with it. That is how every nested node
was treated before #732, and it includes a raw-minted handle the app captured
and nests in branch markup: it is retired with the wrapper, exactly as on main
(`raw_minted_nodes_732.rs` pins both).

The walk is `render_scope::sweep_for_discard`: one pass over the subtree (ids
from `get_children`, document and table borrowed once) that drops the records of
what is about to be discarded and collects the first non-owned node on each
branch without entering it; the helper detaches those, then discards with
`NodeHandle::discard_swept`. `show_dom`/`match_dom`/`reactive_component_dom`
sweep before disposing the old scope; a parked `for`/`virtual_list` row sweeps
at release, by its scope's id. The tables are per document (`Ancestry`), held
by that document's `RenderScope`s and dropped with the last one, slot included.
A scope's entry outlives the scope while a node it minted is recorded or a child
entry names it, so a throwaway scope's nodes (a late patch, a spacer) still
chain to its parent. A record goes when its node is discarded or replaced by
`NodeHandle::set_inner_html`; a node that is only detached keeps it.
**`NodeHandle::set_text` over an element's children still only detaches them,
and collects later** (#1487). The children the element's own render built —
minted by the scope that minted the element, or one descended from it — are
filed under that scope (`Ancestry::orphans`; under its nearest live ancestor if
it is gone, and not at all if none is), and when that scope drops, after its
cleanups, each one still detached, not retired and with an unchanged minting
record is discarded (`render_scope::discard_filed_orphans`; a captured handle
inside is taken out first, with no child observer told,
`late_child::without_notifications`). Orphans are filed per node (`filed`,
with a per-scope set), so a host toggling text over one kept child holds one
entry, and any `NodeHandle` insertion verb (`append_child`, `insert_before`,
`insert_after`, `replace_with`) unfiles the node it puts back
(`render_scope::unfile`, one `Cell` read while nothing is filed): from then on
it is an ordinary node, kept at the scope's end if it is in a tree then (and
filed again, like any node, if `remove()`d — #1508 below). The
record check matters only for a node put back through the backend directly,
whose id `rinch-dom` may free and re-issue. So every handle re-inserts while its
scope lives — a static component's handed children share its caller's scope,
and a component may keep a handle to its own child — and a branch's orphans go
with the branch. Before, every orphan stayed in the node and minting tables for
the life of the document: +300 / +300 per 100 show/hide cycles of
`div > (span > text, span)` set over with text, in Chrome 155 and on the mock.
A child the render was handed, or with no record, is only detached. A long-lived
scope's orphans live as long as it does. A minting record carries a text bit
(`Minted`), so a write to a scope-minted text node — every reactive `{|| text}`
— asks the backend nothing.

**`NodeHandle::remove()` files the node the same way** (#1508): under its
minting scope, or that scope's nearest live ancestor
(`render_scope::file_removed`; not at all with no record or no live scope on the
chain), so a node a branch built and then `remove()`d with the handle dropped
goes with the branch — it was +200 nodes and +200 minting records per 100
show/hide cycles of `div > (span, span)` with both spans removed. Any insertion
verb that actually inserts it unfiles it (`replace_with` only once the replacement
is in), `discard()` unfiles it, `remove_child` and the node `replace_with`
displaces are filed the same way, and the scope's end discards it only if
it is still detached then. One hole the ordering opened: a helper hiding a
branch sweeps, **disposes the branch scope, then detaches** what it captured —
and the dispose can drop the scope that minted a captured node (a cache owned by
the branch's component), so a `remove()` after it finds no live scope. So the
sweep itself files each captured node it hands back, marked `doomed`, and the
scope's end discards a doomed orphan even while it is still attached (the
helper's `remove()` then re-files it undoomed if its scope lives on).
`RenderScope`'s `Drop` now runs `dispose_in_place` first, so a node a cleanup
removes is filed while the scope still counts as alive, and drains its filed
nodes in a bounded loop (a discard can file a captured node under the same
scope). A scope dropped while its document is borrowed discards nothing.
Cost: one ancestry lookup per `remove()`. Pins: `node_lifetime_tests`
(`removed_children_of_a_branch_go_with_the_branch`, the re-insertion and
captured-child fixtures, `a_dropped_cache_of_pairs_no_longer_leaks_its_rows`),
`cache_scope_733_tests::r4_a_dropped_cache_leaks_no_cached_node`.
Pins: `reinsertion_tests::text_over_children_1487`,
`rinch-macros/tests/it/text_over_handed_children_1487.rs`,
`rinch-dom/tests/it/bidi_caret_and_selection/text_over_children_1487_tests.rs`,
`rinch-web/tests/it/document/text_over_children_1487.rs`. Cost: one
hash insert per minted node, and the sweep per hide — and every plain
`NodeHandle::discard()` sweeps its subtree too (`sweep_for_discard(self, None,
..)`), including the editor's `ViewDesc` discards; on web each `get_children`
there is a JS call. Measured: +9.8% instructions on a 1000-row hide (`shell::branch_hide` in
`rinch-bench`). Pins: `reinsertion_tests` (the `*_nested_*`, `*_later_*`,
`virtual_list_*`, `a_late_child_*`, `depth_three_*` and table-growth fixtures),
`render_scope::ancestry_tests`, `rinch-core/tests/it/raw_minted_nodes_732.rs`,
`rinch-editor-view/tests/it/editor_in_branch_732.rs`,
`rinch-components/tests/it/list_in_branch_732.rs`,
`rinch-web/tests/{reinsertion,branch_reclaim_732,editor_in_branch_732}.rs`,
`rinch/tests/main_thread/embed_drop_minting_732.rs`.

**A cache filled from inside the closure builds with `build_cached` (#733,
#1454).** A `view` closure that builds *lazily through the row's own scope* and
caches afterwards owns its row by this rule, so the first removal discards it —
and disposes every effect, signal and handler it made, on every backend (the
reactive half is #141's rule, not the node rule). A branch closure or a
`render_fn` can build its cached subtree outside itself and capture it; a `for`
view is only ever handed the row's scope. So the view asks for one that is not
the row's, and gets back one owner for everything it builds:

```rust
move |id: u32, s: &mut RenderScope| {
    if let Some(hit) = cache.borrow().get(&id) {
        return hit.node();
    }
    let entry = s.build_cached(|__scope| rsx! { article { {id.to_string()} } });
    let row = entry.node();
    cache.borrow_mut().insert(id, entry);   // HashMap<u32, Cached>
    row
}
```

In `rsx!` that closure is the `for` body, where `__scope` is the row's scope:
`for id in ids.get() { {cached_tab(__scope, &cache, id)} }`
(`rinch-macros/tests/it/rsx_for_cache_scope_733.rs`).

`RenderScope::build_cached(&self, f) -> Cached` is `cache_scope()` plus
`build(f)` with both results kept in one value. `cache_scope()` is
`RenderScope::new` on the same document: no ancestry parent, so no hide or row
removal discards what it mints, including a cached node nested in row-built
markup (the #732 walk takes it out first). `build` runs `f` with the scope as
the **ambient owner**, so a `Signal::new`, memo or `onclick` made while building
is the entry's and not the row's. **`Drop for Cached` is the eviction**:
`scope.dispose_in_place()` (cleanups run while the node is live), then
`node.discard()` (detaching it if shown); dropped while the document is
borrowed, it disposes and leaves the node. So dropping a `HashMap<K, Cached>` —
what happens when the component owning the cache unmounts — evicts everything;
no `on_cleanup` drain. `Cached::scope()` is `&mut` to the entry's scope for
later additions.

**The low-level pair is still public** (`cache_scope` + `build`), and with it
the caller holds `(NodeHandle, RenderScope)` and releases the two in step:
building through the scope's `&mut` without `build` leaves the row's signals
dead; discarding the node and keeping the scope keeps its effects running
against a retired node. Dropping both without a discard **used to** strand
every cached node in the backend (+200 over 50 mounts of a 2-row list, mock and
Chrome 153) — since #1508 a cached row the hide detached goes with its scope, so
that shape is flat too (`cache_scope_733_tests::r4_…`), and a node still shown
when its pair is dropped stays (nothing detached it).

**A retired node handed to an insertion verb is counted, and a `tracing`
warning is emitted for it** (#1456; before, only the node a helper closure
*returned* was asked). `NodeHandle::append_child`, `insert_before`,
`insert_after` (asked before it looks for the anchor's parent, so a cached row
after a retired one is still seen) and `replace_with` call
`render_scope::note_retired_insertion`, which asks `DomTree::is_retired`,
bumps a per-thread counter (`dom::__retired_insertions() -> (insertions,
warnings)`) and logs one `tracing::warn!` per node, for at most 32 nodes **per
document** — the set lives in the document's `Ancestry` and goes with it; a
document with no `RenderScope` is counted, not logged. Every helper inserts
through those verbs, so the nested shape (`for t in tabs { div { {cached} } }`)
is seen as well as a returned root. Limits:

- **Only the desktop shell shows the warning by default.** It is the only place
  rinch installs a `tracing` subscriber, and since #723 `rinch-dom` retires what
  it discards, so the row is lost there too and the warning fires;
  `rinch-web` installs none (#1455) and a `cargo test` run prints none. A test
  asserts on the counter.
- Cost: one `is_retired` per insertion (a checked slab lookup on `rinch-dom`, a
  map lookup on web and the mock).

Pins: `reinsertion_tests::lazy_memo_733`, `cache_scope_733_tests` and
`node_lifetime_tests` (mock), `rinch-web/tests/it/document/for_memo_733.rs`,
`for_memo_733_shapes.rs` and `node_lifetime.rs` (Chrome),
`rinch-macros/tests/it/rsx_for_cache_scope_733.rs` (the guide's recipe, compiled).

Every other release site says the verb outright, because it knows: the editor's
`ViewDesc` diff (popped children, kind-changed blocks, placeholder, selection
rects), `virtual_list`'s drained spacers, `Stepper`'s replaced default glyph,
and DevTools' rebuilt panels all `discard`.

**"Takes its whole subtree with it" is true of everything *in* a subtree, and a
node in none is never reached.** An `rsx!` component site mints a scratch
`<template>`, builds the site's children into it, and hands them to
`Component::render`, which re-parents the ones it adopts; the container is then
dead and attached to nothing, so no walk from a branch's content root can find
it. That is `rinch_core::dom::release_scratch_container`, called at the three
codegen sites and at `element.rs`'s `Element::Component` arm — one orphan per
component render otherwise, measured at **+99 over 198 toggles** of
`if open { Card {} }` in Chrome and on the mock alike. Anything still under the
container was not adopted and leaves with it, by the same ownership rule one
level down.

Two ordering facts that fall out and are easy to get wrong: the verb is chosen
**before** the branch scope is disposed, so a cleanup that re-parents a
scope-built node during disposal cannot rescue it — and it is *applied*
**after**, so a cleanup still reads its own node live and mounted. That holds for
all four helpers; a `for` or `virtual_list` row got it with #356, whose rows used
to be discarded mid-pass with the scope disposed at the end, which on web left
the row's cleanup reading `None` off a retired node. A row cannot be disposed
where the reconcile takes it out (disposal runs user code under the list's
`RefMut`s, #141), so it is **parked** — node, verb, scope — and torn down after
the borrows are released (`for_loop::release_parked`), skipping a node a live row
holds again. And the scratch container is
released **after** `Component::render`, so the children it adopted have been
re-parented out by then.

**Getting it wrong is silent either way**: `remove` where `discard` was meant
costs memory on web, `discard` where `remove` was meant costs the subtree. The
suite pins **both** directions for every helper — a re-show fixture and a
node-count-over-200-toggles growth fixture, on the host through the mock and in
real Chrome through `NODE_REGISTRY`. A round of PR #728 had only the re-show
half for `show_dom`/`match_dom` and leaked one subtree per toggle in a browser
with the board green.

This divergence is what #719 was. `rinch-web`'s `remove_node` used to prune both
maps, so on that backend alone the first hide retired the id and every later show
inserted nothing — reproduced in Chrome 150, silent, no error anywhere.
`crates/rinch-core/src/dom/mock/` is the host-runnable oracle for both verbs
(it retires a discard and keeps a remove), which is why a `remove`/`discard`
mistake now fails `cargo test` rather than only a browser.

### Never queue a handler id for later delivery (#141)

An event handler belongs to the scope that registered it, and disposing that
scope frees it (#141 PR4: the dispose fixpoint unregisters a scope's handlers
first). An `EventHandlerId` is only a number: a `data-rid` attribute, or an id
put in a queue, outlives the handler it names, and nothing removes either when
the handler goes. So **no deferred delivery may carry a handler id** — a queued
"element clicked" event, a native event, a message drained on a later turn —
because the branch, row or component that owned the handler can be disposed
before the queue drains, and the id then names nothing. Either carry the callback itself (a `Callback` or an
`Rc<dyn Fn()>`, which keeps it alive for the delivery), or re-check liveness
when the queue drains with `rinch_core::events::has_click_handler(id)` and drop
the event when it answers false. The synchronous dispatchers already do the
second: walking an ancestor chain, they skip a node whose handler is gone and
keep walking, rather than consuming the event on its behalf.

### Which owner a handler runs under: its creator's (#3027)

A handler registered with `register_handler` (and its siblings) re-enters the
owner that was ambient when it was **registered** (#141). For a component's own
handlers that is right: the component wrote them, and their captures are its.
It was wrong for the handler an app hands a component as a prop. A component
with a reactive struct prop is rebuilt, struct and all, inside
`reactive_component_dom`'s per-render scope, so `Button::render` registers the
app's `onclick` under that render's scope. A task the click spawned
(`busy.set(true); spawn_local(..)`) was adopted by that scope, and the
re-render the click's own write causes, when its batch ends, disposed the
scope and aborted the task before its first poll.

The rule now, the one menu items already follow (#183): **an app callback
runs under the owner ambient where it was created.** Every kind (`Callback`, `ValueCallback`, `InputCallback`,
`FileDropCallback`, `ScrollCallback`) captures a `CreatorOwner` in its `new`
and runs its function under it, inside the `Rc` itself, so a call through the
public tuple field gets it too (a callback built from the tuple field directly
captures none). The capture is a `Weak`: a stored callback never keeps its
creator alive. On a re-rendering component the struct is built inside the
render, so `rsx!` converts each `on*` prop under `__scope.caller_owner()`, the
owner `reactive_component_dom` captured where the component was placed and
hands each per-render `RenderScope`; everywhere else that is empty and the
ambient owner already is the caller's.

- Why creator and not "the stable outer owner" for everything: a handler's
  captures were made in its creator's scope, so running under it guarantees
  what it captured lives as long as what it starts. A `Button`'s *own* internal
  handler captures that render's signals; moving it to the outer owner would
  let its task outlive them.
- A `for` row, `if` branch or `match` arm is the creator for a handler written
  inside it: removing the row or hiding the branch still cancels the task, and
  a re-render of the row's component does not.
- No live owner at creation, or a creator that has unmounted since: the
  callback runs under the dispatch-time owner, rather than pushing "no owner",
  so what it creates still ends with a live component.
- `untracked_handler` (current observer) and the owner push (owner stack) are
  independent; batching is unchanged.

**The caller-owned region (#3030).** The same holds for handlers written among
the **children** of a re-rendering component: they are rebuilt inside its
render too, an element's `onclick` straight through `register_handler` and a
plain component's `Callback::new` alike, and a nested re-rendering component's
`reactive_component_dom` used to capture that render as its caller. Only
`rsx!` knows which code the caller wrote, so the macro marks a region
(`DomCodegenContext::caller_region`): a re-rendering component's children,
down to the next `for`/`if`/`match` body, extended by a nested re-rendering
component. Inside it:

- each element handler is wrapped in `CallerHandler::begin(&__rinch_caller_owner)`
  (`.plain`, `.input`, `.scroll`, `.key`, `.wheel`, `.file_drop`,
  `.files_drop`, by argument shape). It is still *registered* in the render's
  scope, so its registry entry is freed with that render; it *runs* under the
  caller's owner (the wrapper's push is innermost);
- each plain component's `on*` prop is converted with `.prop(value)`;
- a nested re-rendering component is placed with
  `reactive_component_dom_for_caller(.., __rinch_caller_owner.clone(), ..)`,
  so its own props and children are the outer caller's too, at any depth.

A re-rendering component's own `on*` props use `.prop(value)` as well. In every
case the **value is evaluated where it is written** (the render), and only the
conversion to a callback runs under the caller's owner.

- **Boundaries.** A `for` row, `if` branch or `match` arm body is the creator
  of what is written in it (`push_closure_frame` ends the region): its handler
  runs under the row's owner, so removing the row cancels the task, and so does
  a re-render of the component around the `for`, which rebuilds the row.
- **What one render made stays that render's.** `CallerHandler::begin` takes
  the ambient (render) owner's footprint — owned resources, adopted effects,
  child scopes, cleanups — before the handler expression is evaluated (a method
  receiver is evaluated before its arguments). If evaluating it changed the
  footprint (`{ let s = Signal::new(0); move || .. }`), the handler holds
  what the next render frees, and runs under the render's owner instead: its
  task ends at the re-render rather than reading a freed signal later, and
  re-rendering adds nothing to the caller per render. `let` is accepted in
  `rsx!` children only inside control-flow bodies, which end the region, so no
  binding made among the region's children reaches a handler there.
- Not covered: code outside the `rsx!` that wrote the component — a helper
  `fn row(__scope) -> NodeHandle` called among the children has its own
  `rsx!`, and its handlers are that render's, as is everything else the helper
  made while running inside it.

Pins: `rinch-macros/tests/it/rsx_handler_task_owner_3027.rs` (the repro, unmount,
a `for` row), `rinch-macros/tests/it/rsx_handler_task_owner_3030.rs` (an element
handler, a plain and a re-rendering component, each in a re-rendering parent
and two deep; an `oninput`; a `for` row; a handler whose expression creates a
signal; no per-render signal on the caller), `handler_owner::tests` (the
codegen), `reactive::caller_owner_tests` (every callback kind's capture, the
dead-creator fallback), `rinch-web/tests/it/document/handler_task_owner_3027.rs` (Chrome,
Firefox).

### Usage

Components use `#[component]` and return a `NodeHandle`:

```rust
use rinch::prelude::*;

#[component]
fn counter() -> NodeHandle {
    let count = Signal::new(0);

    rsx! {
        div {
            // Closure syntax {|| ...} creates a reactive Effect
            p { "Count: " {|| count.get().to_string()} }

            // Reactive styles also use closures
            div {
                style: {|| format!("width: {}px", count.get() * 10)},
                "Progress bar"
            }

            button { onclick: move || count.update(|n| *n += 1),
                "Increment"
            }
        }
    }
}
```

The closure syntax `{|| expr}` tells the macro to create an Effect that:
1. Runs the closure and renders the initial value
2. Tracks which signals are read inside the closure
3. Re-runs and updates only that DOM node when those signals change

The value may be any `Display` type. The effect formats it into a scratch
buffer per thread (`rinch_core::dom::with_formatted`, #3275), so formatting
allocates nothing once the buffer has room: return a `&'static str`, a value
the app owns, or a type whose `Display` formats straight from the signal,
rather than building a `String` in the closure. An identical write is a no-op in the
document, and a `style:`, `class:` or style shorthand binding that re-runs with
the value the node already holds writes nothing at all (#3389): each compares
with the node, never with what the binding last wrote. See
`docs/internals/memory.md` ("`rsx!` reactive bindings", "Unchanged runs below
the macro").

Without the closure, expressions like `{count.get()}` are captured once at initial render and never update.

### How It Works

1. **Initial Render**: Component runs once, creating DOM nodes via `RenderScope`
2. **Effect Setup**: Dynamic expressions (`{|| expr}`) become Effects with NodeHandles
3. **Signal Changes**: Effects run and surgically update their target nodes
4. **Batched Updates**: Multiple updates are collected for efficient re-layout

**Execution order is a contract** (#154): effects observing the same signal run in **registration order** (the order their `Effect`/`Memo` was created), and the pending queue drains FIFO — so an effect registered *after* an `rsx!` tree sees the post-patch DOM in the same flush ("run me last"), and a signal written from inside an effect queues its observers *behind* the current flush rather than preempting it. **The one exception is the running effect itself** (#343): a write flushed while its own body is on the stack — any write made with no batch open, and every flush runs with the batch closed — skips that effect rather than queueing it, so a cleanup of a scope the body disposes cannot re-run the disposing effect (that is what keeps `for_each_dom`'s reconcile from re-running for a row's cleanup write). A body running inside an **open** batch (`Effect::new`/`Effect::run` in a handler) queues its writes, and does re-run for them. Deliberate, not a bug: queued, a body that disposes a fresh scope each run would never settle. Pinned by `reactive::effect::self_wake_tests`. Enforced by `BTreeSet<ObserverId>` subscriber sets (ids are monotonic and never reused, so ascending id *is* registration order) plus `pop_front` in `flush_effects`. Don't swap either for a `HashSet`/LIFO. See `docs/src/guide/reactivity.md#execution-order`.

**A node outside the document is not styled** (#651, #668). `set_attribute` /
`remove_attribute` / `set_style` record the node in `tree.invalidation.style_roots`, and
`resolve_styles` **drops** an entry whose node is not connected to the document
before cascading anything — "what is this element's style?" is a question CSS
answers only for elements in a document. It used to answer anyway, against no
parent at all, which is a cascade in which every inherited property lands on its
*initial* value and no descendant selector can match:

- **Unmount.** A removed subtree recascaded to `font-family: serif` / `color:
  black`, and `build_ifc_layouts` — which collects its roots from the whole node
  slab rather than by walking the document (#628) — reshaped its text in serif
  from there. That is where #654's serif came from.
- **Mount.** A component classes a child before splicing it in, so anything that
  resolves in that window cascaded the child parentless *and* set its
  `has_been_styled` flag. Its first real resolution then read as a **change** on
  an already-styled node, which is exactly what `transition` waits for: every
  mount of a component sized by a modifier class on its wrapper (`Checkbox`,
  `Switch`, `Select` all are) animated to its own size. A browser never animates
  there, because an element enters the document already carrying its final style.

Two consequences worth knowing. **A detached node's `computed_style` is now
whatever it last resolved to *in* the document** — a never-attached node's is the
default `ComputedStyle` — rather than an invented parentless cascade. Every
reader keeps working. Paint and hit testing never see one, since both walk from
`tree.body_id`, and so do `query_selector` and an unscoped `dom_tree`; but
`dom_tree` takes a `root_id` and hands it straight to the serializer, so
**`dom_tree(root_id: <a detached id>)` does reach one** — and what it reports is
that last in-document style, where before this change it reported the parentless
cascade's `serif`. And connectivity is asked at **resolve** time, not where the
entry was pushed, so a node classed while detached and spliced in before the next
layout is still styled by that same entry. Entering the document is what styles a
node, through `recompute_node_styles_recursive`, which every insertion route ends
in (`append_child`, `insert_before`, `insert_child`, `replace_node`) — except a
styled node moved within its own parent, which never left and keeps its style
(#914, see **Style invalidation**).

**A subtree that leaves the document loses its before-change style** (#699) —
the same rule as above, read from the other end. A node styled while it was
*connected*, then detached, used to keep `has_been_styled` **and** the
`computed_style` it had in the document; so if an ancestor's class changed while
it was out, its re-insertion resolved to a different value, the cascade read
old ≠ new on an already-styled node, and the box **animated in from a style the
user never saw**. `RinchDocument::detach_subtree_styles` now clears the flag and
cancels any running transition **and animation** for the **whole removed
subtree**. Cancelling the transition is not optional — `tick_transitions` walks
`tree.animations.active_transitions`, not the document, so one left behind would go on
writing interpolated values straight through the re-insertion. Cancelling the
*animation* is a separate repair riding along: an animation has no declared
duration to expire, and the desktop shell keeps asking for frames while
`tree.animations.active_animations` holds a running (not paused) animation, so a removed
`Loader` kept an app rendering forever.

**Five places in `dom_impl/` (`tree.rs`, `content.rs`) write `parent = None`; four
call the helper.** `remove_node` (every reactive removal funnels through
`NodeHandle::remove`), `remove_child`, `replace_node`'s displaced `old`, and —
least obviously — **`set_text_content` on an element with children**, which
orphans every one of them without freeing the slab, so a handle the app still
holds stays alive and styled. That fourth one was missed on the first pass, when
this paragraph said "the three routes"; it is the count to re-check against
`grep -n '\.parent = None'` if a sixth ever appears, because an unhooked one is
silent. The fifth is `set_inner_html`, safe by **destruction** rather than
reset — it calls `NodeTree::remove_subtree`, which frees the entries and drops
both animation maps with them.

Three things it deliberately does not do.

- **It does not clear `computed_style` or `text_layout`.** A detached node still
  reads back as it last did in the document (above), and the re-insertion's own
  staleness gates compare against that same style to decide whether to re-shape
  the text (#654, #661, #678). The flag is what the transition reads; the value
  is what everything else reads.
- **`display: none` is not a detach**, and does not need to be (**#703**). §3
  asks whether an element is being *rendered*, not whether it is in the
  document, so the cascade answers that half itself: before starting a
  transition it checks the node's display **before** the change as well as
  after, then walks its ancestors — `display` does not inherit, so a box under a
  hidden wrapper computes `display: block` and its own style says nothing. A
  change made while an element is hidden lands outright, so it is already at its
  new value when shown; an element that stops being rendered has its
  transitions cancelled, and so does everything under it. `visibility: hidden`
  is **rendered** and still transitions.
  **The rule this puts on the component library**: *an overlay that animates
  must stay rendered — animate `opacity`, `visibility` or `transform`, never
  toggle `display`* (**#751**). A `display` flip cannot transition on **either**
  backend, because a browser refuses it for the same reason, which is what
  `@starting-style` and `transition-behavior: allow-discrete` exist for.
  `Drawer` was the one component that had it backwards: its root toggled
  `display: none` while its panel transitioned `transform`, so the slide-in ran
  on desktop only until #703 and had never run on `rinch-web` at all. Its closed
  state is `visibility: hidden` now, like `Popover`'s — hidden, still rendered,
  and — once its close has run — out of paint, hit testing and the Tab order
  on both backends (for the 300ms slide-out the root is held `visible` and
  still paints, takes clicks and is tabbable, as in a browser; #759).
  **Out of paint now covers the content, not only the box** (#829): desktop used to gate only a hidden
  box's own background, border and shadow, and went on drawing the text its
  IFC laid out — so a closing `Drawer` or `Popover` left its title and body on
  screen, with no panel behind them, for the length of the slide or fade.
  `paint::text::TextMask` now gives each IFC text range the visibility of its
  text node's parent element and drops hidden glyphs (and their share of the
  underline, line-through and `text-shadow`, and of the wavy underline
  `paint_wavy_decorations` draws, cluster by cluster) glyph by glyph, since a
  `display: contents` wrapper that differs only in `visibility` shares its
  neighbours' Parley glyph run; inline backgrounds, SVG shapes, scrollbar
  thumbs, a `RenderSurface`'s frame, the `filter` overlay and the read-only
  selection highlight are gated too. Because visibility is read at paint time,
  a box-less inline's restyle dirties its IFC root's rect
  (`compute_dirty_region`), or the incremental frame would keep the old text.
  A hidden span on a line `text-overflow: ellipsis` cuts is hidden too: the
  cut keeps the lines and their text ranges (#853, #1100). Known exceptions, each filed: a hidden `data-viewport`'s layer is still composited (#854; paint stopped clearing its box in #1866), a
  ligature across a visibility boundary follows the wrong end (#852). A
  `visibility: visible` descendant is drawn, as in CSS, and since **#843**
  hit testing hits it too. A closed overlay with no visible descendant is
  skipped whole by paint and the stacking collector (**#2137**), so it costs a
  frame nothing.
  `rinch/src/app/tests/overlay_animation_audit_tests.rs` holds one fixture per overlay
  and fails the moment a transitioned property starts changing on a reveal pass.
  **The close animates too** (#413, #759): `TransitionProperty::Visibility`
  interpolates by css-values-4's rule (every progress strictly between 0 and 1
  is `visible` when an end is — `transition::interpolate_visibility`), and the
  closed state of `Drawer`/`Popover` carries `transition: visibility 0s linear
  <duration>`, so the root stays visible through the slide or fade and hides at
  its end. Its animated value reaches descendants by a hand-down of its own
  (`color` and `font-size` go through the cascade instead, #777): rinch's
  children take their style from Stylo, which knows
  nothing of rinch transitions, so `transition::propagate_inherited_visibility`
  hands the held value down to every descendant whose `visibility` is
  inherited (read from its Stylo rule chain, each rule at its own importance;
  one that declares its own is not reached), after every cascade pass and
  whenever a tick moves the value. The cascade also gives an inheriting node
  that declares its own `visibility` transition (`Checkbox`/`Radio`'s
  `transition: all`) the *animated* value of the ancestor it inherits from as
  its after-change `visibility` (`transition::animated_inherited_visibility`;
  only such nodes pay the rule-chain read — doing it for every descendant cost
  `drawer_toggle` +0.8% for nothing), so it starts nothing on the close pass;
  the hand-down starts that transition when the held value flips, which is
  Chrome's order. And a running `visibility` transition whose current value
  already equals a new after-change value that is not its end is cancelled
  (§3 item 4.1 — `diff_animatable` sees no change there, so a reopen during a
  checkbox's own hide, or of a two-way `transition: visibility` root, used to
  run on to `hidden`). The cancel is made in two places: in the cascade, for a
  node whose own after-change value arrives by restyle, and in the hand-down,
  for a descendant whose inherited value comes back through the walk — a
  checkbox under a two-way root reopened after the root hid: on the reopen pass
  the checkbox inherits the root's animated value at p = 0, which is still
  `hidden`, so its hide is retargeted rather than cancelled, and `visible` only
  reaches it on the next tick, by the hand-down. A
  transition on `color` or `font-size` reaches descendants by another route,
  the cascade itself (#777, #787; "Animated `color` and `font-size` go through
  the cascade", at the end of this page). Reopening
  mid-close works because §3 item 3 is implemented now (#693,
  `transition::cancel_unmatched_transitions`): a running transition whose
  property no longer matches `transition-property` is cancelled on the next
  cascade of its node. *Matches*, not *transitions*: an item of `0s` still
  matches its property, and so does the initial `all 0s` of a node that
  declares no `transition`. So `transition: width 0s`, a list of only `0s`
  items, or no declaration leaves a running `width` transition running, as in
  Chrome, while `none` or `opacity 0s` cancels it (#3416;
  `crates/rinch/tests/it/transition_zero_list_3416.rs`). Before, a list of only
  `0s` items was dropped as no list at all, which cancelled, while
  `opacity 1s, width 0s` did not. The cascade reads the full list
  (`TransitionSpec::extract_from_stylo`) only for a node whose list can start a
  transition (`TransitionSpec::list_can_start`) or that has one running; every
  other node carries none, so the initial `all 0s` costs nothing. A new target
  under such a list cancels by §3 item 4.2 (no combined duration). The reopen
  still cancels a pending `visibility` hide when the shown state declares no
  `transition`: its current value is already `visible`, which is §3 item 4.1. The #912 pause applies from the close, so a spinner
  slides out frozen — what a browser does with the same CSS.
- **A `@keyframes` animation on a hidden element does not run either**
  (**#747**), and that one is not only a paint question: the desktop frame clock
  schedules another frame whenever `tree.animations.active_animations` holds a running
  (not paused) animation (`app/about_to_wait.rs`), so a `Loader` in a
  `display: none` panel kept an app rendering at full rate with nothing on
  screen moving. css-animations-1 §3 is
  stricter than the transition rule it sits beside — an element that is not
  being rendered has no animation *effect* at all, and is shown again with a
  **new** animation from t=0 rather than the one it had. So the entries are
  dropped rather than parked (parking them would leave the frame clock running,
  which is the whole complaint), and three things happen in the cascade:
  nothing **starts** on a node that is not rendered, everything under a subtree
  that **stops** being rendered is dropped, and everything under one that
  **starts** being rendered again is started afresh. The last is not
  symmetry for its own sake — a node shown by an *ancestor* need not be
  re-cascaded at all, because `set_style` invalidates the one node it was
  written to, so without the walk a panel un-hidden that way would come back
  with its spinner permanently still. For the same reason each node whose
  animation or transition is dropped is queued on
  `Animations::animated_recascade` (#3984): its `ComputedStyle` holds the last
  sample, which from two levels down no cascade replaced, so a `to`-only
  `visibility: hidden` fill started again from `hidden` and a transition
  cancelled half way stayed half way. None of the three reads
  `transitions_enabled` (**#762**, below): the walk ran behind that flag when
  #747 landed, so a panel shown by an inline write on a cascade before the first
  layout completed kept its spinner still until something re-cascaded it.
- **`visibility: hidden` runs an animation, and that costs a frame clock.** It
  is the same answer the transition rule gives — such a box is rendered — and it
  is what a browser does, measured in Chrome. But an animation has no duration to
  expire, so the cost is not a one-off: after #751 made the closed `Drawer`
  `visibility: hidden`, a `Loader` inside a **closed** drawer kept animating and
  kept the app rendering until #912 paused it (below). Measured before that, on
  the software backend at 804x600, closed
  drawer, 20 idle frames: **20/20 asked for a redraw at 2.53ms per tick+paint**,
  where the `display: none` spelling asked for 0. That is accepted, not
  overlooked — the two rules cannot disagree without desktop diverging from the
  web — and the cure belongs to the component: `animation-play-state: paused`
  on a closed overlay's subtree. **That cure works since #763.** A paused
  animation keeps its `ActiveAnimation` entry (its frozen sample is still
  written into `computed_style` on every cascade), but `tick_animations`
  neither counts it nor marks its node dirty, and the `AboutToWait` guard asks
  `NodeTree::has_running_animations()` rather than whether the map is empty —
  so it schedules no frame, on desktop or through the Android loop. Resuming
  continues from the frozen time. A paused *typography* animation is measured
  **by each cascade that writes its sample, and never per tick** — and that is
  not free, because a cascade of such a node now always re-measures and re-runs
  Taffy, whether or not the sample moved. Measured, release, 500 rows: a
  one-row colour-only hover goes **0.143 → 0.679ms** when that row carries a
  paused `font-size` animation (one extra Taffy compute per hover), and a
  whole-document colour-only restyle **16.1 → 45.1ms** with all 500 rows
  animated. It is bounded by "nodes carrying a text-measure animation", which
  is rare, and `main` paid a compute *every frame* for the same node. The
  narrowing is available and **not done**: compare the node's old
  `computed_style` with the post-animation style instead of asking only whether
  an animation has a `font-size` stop. A finished
  `forwards`/`both` animation is the same shape (**#782**): the tick that
  finishes it writes the fill and dirties the node once
  (`ActiveAnimation::settled`), and after that it is kept, re-applied and
  not counted. That includes a zero-duration **infinite** one
  (`0s infinite forwards`): its active duration is `0 × ∞ = 0`, so it is
  finished at its delay's end, as in Chrome 155 (#786). A finished animation
  **without** a forwards fill (`none`/`backwards`) is kept too (**#783**), as a
  settled marker with no sample, and for a different reason: it is what stops
  the next cascade — an unrelated class, a pause, a theme toggle — from finding
  no entry of that name and starting the still-declared animation again from
  t=0, which Chrome does not do. Its finishing tick cannot restore the cascaded
  values (`computed_style` holds only the last sample), so it pushes the node
  onto `Animations::ended_animations` and `RinchDocument::tick_animations` calls
  `mark_restyle` on it — on the **originator** for a generated box, which
  `mark_restyle` refuses and whose cascade styles the box (#1023). That cascade
  drops the marker's properties from its transition diff, so the way back is
  not a transition start (the before-change style is the one updated to the
  current time), and clears the list. `start_animations` keeps `settled` only
  while `has_ended` holds (`is_complete`, but a paused animation is asked at its
  frozen elapsed time, so pausing and resuming a finished one costs no frame),
  so more iterations run it again; a new `animation-name`, taking the animation
  away, or `display: none` and back (#747, which drops the marker), starts a new
  one. **The marker lives in `Animations::finished_animations`, not in
  `active_animations`** (review of #2000): a list of rows with a one-shot
  entrance animation keeps one per row for the rows' lives, and in
  `active_animations` every frame of an unrelated spinner cloned all of them
  (2000 rows, debug: 0.003 → ~5 ms per tick). No tick walks the second map;
  `start_animations` looks a name up in both and puts a settled entry without a
  fill back there. Being out of `active_animations` also keeps it out of the
  cascade's `animated_text_measure`, so a finished `font-size` one-shot does not
  make every later restyle of its node re-measure. **Known gap:** the transition
  diff drops the marker's properties whole, so a *real* change of the same
  property in the same frame as the end (a class moving `width` on the
  finishing tick) starts no transition and jumps; the previous cascaded value
  it would start from is not kept anywhere.
  `tests/it/animation_and_transition/finished_animation_no_fill_783_tests.rs` is the pin, and
  `perf_counter_baselines::animation::transform_animation_tick_beside_finished_one_shots`
  pins the frame. A caller of `animation::tick_animations` alone (several
  tests do) gets the marker but owns the restyle. **The component library declares the pause itself** (#912):
  `.rinch-drawer__root--hidden *`, a closed `.rinch-popover__dropdown`'s
  subtree and an unhovered `.rinch-hover-card__dropdown`'s subtree all carry
  `animation-play-state: paused !important` — every descendant rather than a
  list of known spinners, and `!important` because the `animation` shorthand
  resets the play state and `.rinch-loader__oval` ties with the `*` rule on
  specificity. The popover and hover-card selectors use a complex `:not()` that
  is the exact complement of the rule making the dropdown visible (Stylo and
  Chrome both match it). A closed drawer holding a `Loader` now asks for no
  frames and resumes where it paused on open — pinned by
  `perf_regression_tests::loaders_and_drawers::a_loader_in_a_closed_drawer_idles` and
  `paused_animation_frames_tests::a_loader_in_a_closed_drawer_idles_and_resumes_where_it_paused`.
  A browser stops the spinner during a popover's or hover card's 150ms
  fade-out, since the pause lands when the dropdown starts to close. **No
  `*::before` / `*::after`**, so a pseudo-element spinner under a closed
  overlay still runs — on rinch-web, and since #1004 on desktop too, where a
  generated box now carries its pseudo cascade and its `@keyframes` animation
  starts (it did not before, #925), keeping the frame clock running under a
  closed drawer. The box is kept across a cascade of its originator (#1023), so
  such an animation keeps its clock as in Chrome: it restarts when its
  `animation-name` changes, when the pseudo stops being rendered (`content:
  none`, `display: none`) and comes back, or when its originator leaves the
  document and is inserted again (#699), and
  a `transition` declared on a `::before`/`::after` runs. The pause selectors were left
  out because rinch-dom matches pseudo-element rules with no bloom filter
  (#935), so they cost +10% of style instructions on every page loading the
  component CSS (+71% under a closed drawer); now that they would pause
  something on desktop, that trade is worth revisiting (no component in the
  library's stylesheets declares an animation on a pseudo-element today, by a
  grep of `crates/rinch-components/src/styles`). `rinch-bench`'s `drawer_toggle`
  bench, which loads the theme and component CSS, is there to catch that
  class of cost.
  `LoadingOverlay` is the other `visibility: hidden` overlay and declares no
  pause: it takes no children and its own loader has no animated child (#924);
  fixing that needs the pause too.
- **A move is not a detach.** `append_child`, `insert_before` and `insert_child`
  unlink a node from its old parent with the same lines `remove_child` uses, but
  it is back in the document before the call returns — so a row that was
  mid-transition when a keyed `for` reordered the list goes on transitioning
  (`insert_after` is how a reorder moves rows). **Unless the destination is
  itself detached** (**#702**): a mounted node moved into a parent not connected
  to `tree.root_id` has left the document while keeping a parent, so it fails
  the `parent = None` test — and connectivity, not the parent field, is the
  question (#696). `detach_subtree_styles_if_moved_out` answers it at **four**
  sites: the three move verbs plus `replace_node`, which splices its incoming
  `new` into `old`'s parent. Two guards decide: the destination must differ from
  the old parent (a move within one container cannot change connectivity), and
  the child must already have a parent (a node created moments ago is not a
  move). So a **keyed reorder never walks** — counted on 500 rows, it enters the
  helper 499 times and walks 0 — and a reparenting move walks once each.
  **An `rsx!` component site does walk**, which is the non-obvious part and is
  not free of the reset either: the macro builds a site's children into a
  detached `<template>` and `Component::render` then adopts them into a root
  that is *also* still detached (#719), so each adoption is a move into a
  detached parent. Counted on 500 sites of 20 nodes: 500 entries, 500 walks, 500
  resets over 10,000 nodes. The reset is semantically a no-op there (a fresh node
  is already unstyled with empty transition maps) and the cost does not show
  above noise, but "building a tree pays nothing" is true only of nodes appended
  straight into their final parent.
  One narrow behaviour change comes with it: a **mounted** node round-tripped
  out through a detached parent and back in the same pass loses its running
  transitions and restarts its animations, where a browser — whose style recalc
  is batched to the end of the task — never observes the intermediate state. The
  component *re-render* path does not reach it (`reactive_component_dom` removes
  the old output first, so #699 has already reset it); handing a component a
  handle that is mounted elsewhere and still connected does.

**The reactive helpers reach all of that, and `NodeHandle::clear_animations` is
gone** (**#704**). It used to be called before `remove()` by `show_dom`,
`match_dom`, `for_each_dom_typed`'s `Remove` arm and `reclaim_displaced`, and
the component re-render effect, and it stamped a literal inline
`transition: none; animation: none` over the whole subtree and **never took it
off again** — so a branch hidden once could never transition again, for any
reason, which is what a reactive `if` returning a captured `NodeHandle` (the
#654 shape) does on its first hide. It also masked #699 completely: through one
of those helpers, removing that whole fix changed nothing, which is why its
fixtures drive the `DomDocument` API directly.

Deleting the method was safe because every one of the five call sites was
`clear_animations(); remove();`, and `NodeHandle::remove` is
`DomTree::remove_node` — the first of the five routes listed above. The cheapest
evidence was already in the tree: `for_each_dom_typed`'s **`Changed` arm** never
called it, and had no defect. On `rinch-web` the browser cancels a removed
element's transitions itself and treats a re-insertion as a first style, so the
inline write there was redundant at best. (A CSS *animation* does restart on
re-insertion in a browser — that is spec behaviour, not something the stamp was
guarding.) **Do not add a `set_style` of any kind to a removal path**: the node
survives the removal, so anything written there is permanent.
`crates/rinch-dom/tests/it/animation_and_transition/branch_helper_transition_tests.rs` is the pin: seven
fixtures over four of the five sites, three of them on `show_dom`.
`reclaim_displaced` is the fifth and has none — a
`debug_assert!(clobbered.is_none())` sits one line above the call, so a debug
test panics on the assertion before it can get there.

It was not free either, which is why a deprecated no-op shim would have been the
wrong shape too: `set_style` re-merges the node's whole inline `style` string,
re-parses it into a Stylo declaration block and invalidates the node's inline
style, and `clear_animations` called it **twice per node** over the subtree.
Measured on a 500-row list unmounted one row at a time, best of 200 alternated
rounds in one release binary: 340us without the stamp, 5541us with it —
**16x**, about 3.5us per node against the ~11ns per node #699's reset costs
(`crates/rinch-dom/tests/it/detach_reset_bench.rs`, both harnesses `#[ignore]`d).

**Nothing transitions on load, and everything animates on load** (**#762**).
`Animations::transitions_enabled` is set at the *end* of the first
`resolve_layout`, so a freshly mounted tree cannot transition into existence —
and `recompute_all_styles_full` forces it off again for its own re-cascade, so a
theme change applies instantly instead of every element sliding from the old
palette to the new one. Both are rules about **transitions**. A `@keyframes`
animation has no before-change style to be wrong about: it plays its own
timeline, and a browser runs one on the very first frame the element exists. The
two questions used to be asked with one `if`, and the cost was two bugs — an
animation present in the first frame never started at all (an embedded
`RinchContext` at a fixed size, where no later event re-cascades the tree, kept
a dead spinner for good), and a theme change stopped **every** animation in the
document permanently, so toggling dark mode killed every `Loader`, `Skeleton`
and `Progress` stripe in the app. The animation half of
`apply_stylo_styles_to_taffy` now reads no flag at all, and
`recompute_all_styles_full` no longer clears `tree.animations.active_animations`: the
re-cascade matches each running animation by name and **keeps its clock**
(`start_time_ms`, `paused_elapsed_ms`, `play_state`). Measured in Chrome, replacing
a `<style>` element's text under a running animation leaves `currentTime`
untouched — so preserving is right and restarting would be the smaller wrong
answer. **The clock is all a kept animation keeps, on every cascade of its
node** (#766, #780, #781; until then only `recompute_all_styles_full` refreshed,
behind a `NodeTree::refreshing_animations` flag that is gone). On a class change,
a hover, a `<style>` append (a sheet carrying `@keyframes` takes
`flush_stylist`'s whole-document re-cascade, #884), a `@media` flip or a theme,
`start_animations`
takes the timing (duration, delay, direction, fill, count, easing) from the
spec, looks the `@keyframes` rule up again — **dropping the animation if no rule
of that name exists any more**, as Chrome does — and re-extracts the stops when
`ActiveAnimation::stop_inputs` no longer holds: the rule's declaration blocks
(held as `Arc`s, so a redefined, removed or newly winning rule compares unequal
and a freed address cannot be reused under it), and **only the base-style
inputs the authored stops read** at extraction. The extractor resolves through a
`keyframes::StopBasis` that records each read (`StopDeps`): an `em` reads the
element's `font-size`, a `rem` the root font size, a `currentcolor` the
element's `color`, and `color: currentcolor` the parent's `color`. A
`to { transform: rotate(…) }` spin reads none, so a hover that moves `color`
re-extracts nothing; a `from { background-color: currentcolor }` reads the
colour and is re-extracted by the same hover. The "root font size" is
`<html>`'s Stylo font size (#2058: it was `tree.root_id`'s, the document
node's, always 16px; `<html>`'s own `computed_style` is not synced either), and
a `font-size` stop's `em`/`%` reads the parent's `font-size`.
**Stops are computed per sample** (#2056): `animation::rebase_node_stops`,
called at the end of `start_animations` and in every `tick_animations`,
compares the inputs a stop read (`StopDeps`) with the node's at that sample —
its *animated* `font-size` and `color` (two passes: `font-size`/`color`
samples first, their own stops reading only parent/root inputs), the parent's
and root's current values — and re-resolves the authored values from the rule
`StopInputs` now holds (`Arc<KeyframesAnimation>`;
`keyframes::rebase_authored_values`), keeping the implicit ones. An implicit
stop whose base is `currentcolor` (`BaseInputs::current_color`, read from
Stylo's computed border/background colours) takes the sample's colour. A
rebase in a tick dirties the node even for a paused or filling animation. A
stop that reads nothing returns at the first check. **No transition starts on
a property an animation with an effect animates** (running, paused or filling; one in its delay without a backwards fill has none, so a transition starts, as in Chrome 157), and `start_animations` gets the
cascaded `new_style` as its base, not `computed_style` with a transition's
sample in it (#2059; css-transitions-1 §3 includes animations in the before-
and after-change styles). An animated `font-size` or `color` also reaches the
node's *other* `em` lengths and its descendants' inherited values, through the
cascade (#787, #777: "Animated `color` and `font-size` go through the cascade",
at the end of this page). Pins: `crates/rinch-dom/tests/it/animation_and_transition/keyframe_stop_basis_tests.rs`.
Otherwise it keeps the stops and re-reads only their **implicit** values
(`keyframes::refresh_implicit_values`): a 0%/100% stop holds the element's base
value for each property the rule animates and that stop does not author (Web
Animations' neutral keyframe) — no other property, so a `to`-only `transform`
spin never writes `color` — and that value follows the base style. Which
properties those are is settled once at extraction (`KeyframeStop::implicit`),
and a cascade reads just those from the base style
(`keyframes::base_style_value`), layout properties included (#767, below). A paused
animation keeps its frozen elapsed *time* across a re-timing, as Chrome keeps
`currentTime`. Repeated names match by position from the end (`k 10s, k 20s`
stays two animations); `ActiveAnimation::position` orders entries split between
the running and finished maps. The cost on a cascade of an animated node is,
per animation, a keyframes lookup, a pointer compare per keyframe plus the
inputs its stops read, and the re-read of its implicit values; an extraction
only when an input it read moved (500 spinning rows under a colour class:
`rinch-bench`'s `animated_list_color`). A node with no animation never
reaches `start_animations`. A viewport change re-cascades the animated node only
if Stylo reports a media-query result changed, which is the case where a
`@media`-held `@keyframes` can have moved. One divergence the theme path reached, now
fixed (**#783**): **a finished one-shot animation replayed on a theme toggle**
— its entry was dropped when it completed, so the full restyle minted it again
from t=0. Chrome does not. The entry is now kept as a settled marker (below).
#747's restart walk — the one that gives a subtree shown by an inline `display`
write its animations back — reads no flag either; it shipped behind this one, so
a panel shown by such a write on a cascade before the first layout completed
kept a still spinner until something unrelated re-cascaded it. The full restyle
reaches the walk as well: the walk runs on a shown panel's cascade before its
descendants' and mints their entries from their pre-restyle styles, so an
`em`-sized spinner under a theme that also changed the font-size starts on the
old basis. Each descendant's own cascade runs after the walk on that pass (and
on a class write that restyles it), and the refresh there re-extracts the stops.
`crates/rinch-dom/tests/it/animation_and_transition/animation_start_gating_tests.rs`,
`full_restyle_animation_refresh_tests.rs` and
`animation_restyle_refresh_tests.rs` are the pins, with the Chrome
measurements and mutant-by-fixture tables in their module docs.

**A `@keyframes` rule without a `from` or `to` stop starts (or ends) at the
element's own computed value, layout properties included** (#767). Stylo hands
the missing stop over as `KeyframesStepValue::ComputedValues`, and
`animation::keyframes::base_style_value` fills it from `ComputedStyle`, one
property at a time: opacity, the background, text and border colours,
background position, transform, `width`, `height`, `padding-*`, `margin-*`,
`border-*-width` and `font-size`. `refresh_implicit_values` fills only the
properties the rule's authored stops animate (css-animations-1 §4, "the
properties being animated"), so a transform-only spinner writes no width or
margin on its ticks and costs no layout. Before, the implicit stop had no `width`, and `to { width: 200px }` on a
100px box sat at 200 from the first frame (Chrome: 150 at 50%). A percentage
base against a length stop interpolates as a `calc()`
(`AnimatableValue::interpolate`, the mixed arms); an `auto` base or margin, or a
sizing keyword, does not interpolate and flips at the midpoint, which is
Chrome 156's answer with `interpolate-size` at its default. Pins:
`crates/rinch-dom/tests/it/animation_and_transition/keyframe_implicit_base_767_tests.rs` (Chrome 156 table
in its module doc). The implicit stop is re-read on every cascade of the node
(#781, above), so a base width changed mid-animation is followed
(`a_base_width_changed_mid_animation_is_re_read`).

**A transition starts between any two length-like values, whatever their
kinds** (#2051). `transition::diff::diff_animatable` compares `width`,
`height`, `padding-*`, `margin-*`, `border-*-width`, the corner radii and
`background-position` by `AnimatableValue::same_computed_value`, the test a
running transition's end value is compared with, so percentage → percentage,
length ↔ percentage (a `calc()`, as above) and `0` → a percentage all start
one, as in Chrome. It used to start `width`/`height`/`margin` only between two
lengths and to compare padding, border widths and radii by `to_px()`, which
reads a percentage as 0: a meter whose fill is a percentage of its track never
eased. The differ decides only that the value changed; whether that starts a
transition is `start_transitions`' question (`AnimatableValue::transitionable`,
#3320). So `auto` against a length is a change too: it starts nothing, and
cancels a running transition so the new value stands (before, a transition
retargeted to `auto` went on writing its lengths until it finished). A size
written with `min()`/`max()`/`clamp()` is held as its large-basis
linearization (`from_stylo/calc.rs`), so a change between two of them eases
between those, the same approximation static layout uses. Pins:
`crates/rinch/tests/it/transition_percentages_2051.rs`.

**`min-*`/`max-*`, the insets, the gaps and `flex-basis` transition**
(#3399). `transition::layout_props` reads each from a `ComputedStyle` and
writes it back, for the differ, `apply_value_to_style`, an implicit keyframe
stop (`keyframes::base_style_value`) and the presented value
(`visible::presented`); `stop_values` reads them from an authored stop. Each
keyword travels as a keyword, so it never interpolates with a length and the
change applies at once (as for `width: auto`, #2051): `auto`, `max-*: none`
(held as `DimensionValue::Auto`), `flex-basis: content` and the sizing
keywords, and a gap's `normal`. `ComputedStyle::gap_row` holds `normal` as the
`0` it lays out as, so `gap_row_normal`/`gap_column_normal` keep the keyword,
and `layout_props` carries a gap as a `LengthPercentageAuto` whose `Auto` is
`normal`. Written back, a size or gap below zero (an overshooting easing) is
clamped to `0`; an inset is not. The insets make `covers_inset` true, so a
node whose `transition` covers one (`all` included) declines the `set_style`
inset fast path and takes the cascade, where the transition starts.
`TransitionSpec::extract_from_stylo` now expands **every** shorthand in
`transition-property` to the longhands it carries (`inset`, `gap`, `padding`,
`margin`, `border-width`, …; only `background-position` and `border-radius`
were expanded, by name), and `find_matching_spec` takes the **last** item
naming a property, itself, by a shorthand or by `all` (css-transitions-1
§2.1): it took the first exact match, then `all`. So a `0s` item is kept in a
list that has another transitioning item, since being last it turns that
property off. Pins: `crates/rinch/tests/it/transition_layout_props_3399.rs`.

**A `transform` transitions and animates by function list, not matrix entry by
entry** (#414). `TransformValue` keeps the list it was composed from
(`functions`; paint, hit testing and layout still read only the composed
`matrix` + percentage coefficients), and `transition::transform::interpolate_lists`
pairs functions by type, pads a shorter list (and `none`) with identity
functions, and decomposes the unmatched remainder the way Chromium does
(Gram–Schmidt shear, shorter-way angle, linear translation). A rotation keeps
its size mid-turn, `rotate(0deg)` → `rotate(360deg)` is a change that spins,
and `none` → `rotate(0deg)` starts a transition, as in Chrome: the padding is
how two lists interpolate, and lists of different lengths are different values
(`lists_equivalent`, #2724; `tests/it/scroll_and_transforms/transform_none_2724_tests.rs` pins Chrome
157). `@keyframes` stops use the same
path; `crates/rinch-dom/tests/it/scroll_and_transforms/transform_interpolation_tests.rs` pins Chrome
153's numbers. Guide: `docs/src/architecture/rendering-pipeline.md`.

**Every easing function eases** (#1564): `steps()`, `step-start`/`step-end`
and `linear(<stops>)` reach `transition::types::TimingFunction` as themselves
(they used to become `linear`), in transitions, `@keyframes` and a keyframe's
own `animation-timing-function`, through one converter. A step reads CSS
Easing 2's before flag (`apply_with_before_flag`: set in the before phase going
forwards and the after phase going backwards; a transition's delay is its easing
at 0 with the flag, not always `from`), and an iteration's start and end
are eased at interval distance 0 and 1 (`ActiveAnimation::interval`), not
snapped to the keyframe. `TimingFunction` is not `Copy` (a `linear()` holds an
`Arc`). The `jump-*` positions parse since stylo 0.21 (with 0.11 such a
declaration was dropped, #1581). Pins: `crates/rinch-dom/tests/it/animation_and_transition/easing_steps_linear_1564_tests.rs`
(Chrome 155).

**One clock, which a test can pin** (#2267). Every time a transition or an
animation reads — the start a cascade stamps (`apply_stylo_styles_to_taffy`),
and the sample `RinchDocument::tick_transitions` and `tick_animations` take —
comes from `RinchDocument::animation_now_ms`: rinch's clock,
`rinch_core::timer::now()` (#2842), as epoch milliseconds, unless
`set_animation_clock_ms(Some(t))` pinned it, after which time moves only by `advance_animation_clock_ms`. The shell
never pins it. The free functions `animation::tick_animations(tree, now)` and
`transition::tick_transitions(tree, now)` take an explicit time and read no
clock, but they skip the document wrappers' pre- and post-passes (the text
measure, the colour brushes, the restyle of a no-fill animation that ended), so
a test of those passes needs the document's tick. Before the pin existed such
tests back-dated `start_time_ms` and let the tick read the wall clock, so the
sample drifted by however long the host stalled between the two: a loaded CI
runner read 58.6px against 55 in `finished_animation_no_fill_783_tests`. The
rinch-dom animation and transition tests pin the clock at `1_000_000.0` before
their first cascade and assert exact samples; a test that needs real time to
pass calls `advance_animation_clock_ms`, never `sleep`.

`now()` is an `Instant`, so `dom_impl::clock_epoch_ms` maps it onto epoch
milliseconds with an origin fixed for the process at first use (`SystemTime`'s
epoch ms then, paired with `Instant::now()` then): two readings differ by
exactly the time between their instants. In an app that is the wall clock, now
monotonic (a system clock set back no longer jumps a transition); under
`TestApp` it is the virtual clock, so `advance_time` moves transitions,
animations and the wheel glide (`smooth_wheel` reads the same clock) and
nothing else does. Pin: `rinch/tests/it/ui_clock_2842.rs`.

**The 3D transform functions are drawn flat** (#405; they used to compute to the
identity, `translate3d` aside). A list holding any of them is composed as 4×4
matrices (`transition::transform::mat4::Mat4`) and **only the result** is flattened —
applied to `z = 0`, divided by `w`, `z` dropped, which is what Chrome draws with
no `perspective`/`preserve-3d` ancestor — so `rotateX(60deg)` halves the height
and `perspective(100px) translateZ(10px)` magnifies by 100/90; a plane at or
behind the viewer (`w <= 0`) flattens to the zero matrix and is neither drawn
nor hit, as in Chrome, and so does a **singular** 4×4 (#1051: `scaleZ(0)`,
`scale3d(1, 1, 0)`, a `matrix3d` with a zero or repeated column), even though
its flattening can be invertible — `scaleZ(0)` flattens to the identity. The
cut is Chrome 153's, measured: a determinant that is not a normal `f32`
(`scaleZ(2.5e-38)` drawn, `scaleZ(1e-38)` not); only
`compose_about_origin_z` applies it, never `compose`, which also feeds
interpolation. A list of planar
functions still composes as 2D affines, unchanged. Every `rotate*` interpolates
as one primitive (common axis → angle lerp; otherwise a quaternion slerp that,
like Chrome's, takes the shorter arc), `perspective(d)` as `1/d`, and
`matrix3d()` pairs with `matrix3d()` only. A mismatched remainder (and a
`matrix3d()` pair) whose 4×4 is not a 2D matrix is decomposed in 3D before
anything is flattened — css-transforms-2's decomposition in Chromium's form, a
2D end still by the 2D one, the quaternion slerped the shorter way — and kept
as a `matrix3d()`, z included (#989, `transform::mat4_interpolation::interpolate_mat4`); such lists
"hold still" only when their 4×4s are equal, so `scaleY(0.5)` →
`rotateX(60deg)` transitions. Not Chrome's: the `perspective` and
`transform-style` properties do nothing; a projective result (`perspective(200px)
rotateY(30deg)`, a trapezoid) loses its `m14`/`m24`. `transform-origin`'s z is
applied before the flattening (`transition::compose_about_origin_z`: the list is
composed as `M · T(0, 0, -z)`, the x and y still at paint), so `rotateY(45deg)`
about `50% 50% 100px` swings 56px left as in Chrome; and `backface-visibility:
hidden` on a box whose **own** transform turns its back to the viewer (Chrome's
`IsBackFaceVisible` on the 4×4 — `scaleX(-1)` is a mirror, not a turn;
`TransformValue::back_facing`) composes it to the zero matrix, so it and its
subtree are neither drawn nor hit, a `position: fixed` descendant included:
the transformed box is its containing block (#997, #1372).
`crates/rinch-dom/tests/it/scroll_and_transforms/transform_3d_tests.rs` pins Chrome 153.

### Animated `color` and `font-size` go through the cascade (#777, #787)

A tick writes a sample into its node's own `ComputedStyle`, and for most
properties that is the whole of its reach. `color` and `font-size` inherit, and
CSS inherits the *animated* value; `font-size` is also the basis of every `em`
length on the node. Stylo had resolved all of those against the unanimated
value, so a `transition: color` on a button snapped its label span to the end
colour, and a `font-size` animation moved neither the node's `width: 6em` nor
its children's text. Measured in Chrome 157 (`tests/it/animation_and_transition/animated_cascade_tests.rs`'s
module doc): a child span inherits the parent's interpolated colour frame by
frame with no animation of its own, and a 32px → 48px `font-size` animation at
its midpoint gives `width: 6em` 240px and a child 40px.

So such a node is cascaded **twice** (`style_resolution/animated_cascade.rs`,
`resolve_styles_recursive`): once by its rules (`Node::base_style`), and once
with its current samples added at Stylo's `Animations` and `Transitions`
cascade levels (`RuleTree::update_rule_at_level`), which is its primary style —
what its children inherit, what `ComputedStyle` is built from. Everything in
`apply_stylo_styles_to_taffy` that needs the *cascaded* value reads the base:
the transition diff, the transition and animation specs, an animation's
implicit stops (#2059). Each tick that moves such a sample — the raw
`transition::tick_transitions` / `animation::tick_animations` included — puts
its node on `Animations::animated_recascade` (`transition_cascade_nodes` /
`animation_cascade_nodes`), the next `resolve_layout` restyles it, and Stylo's
child-cascade rule carries the change down. The tick that finishes one is
included: its restyle drops the samples, or, for an animation that fills
forwards, hands down the fill. So **both lists are read before the tick** and
narrowed afterwards to the nodes it wrote. That tick removes a finished
transition and settles a filling animation, and `animation_cascade_nodes`
leaves settled ones out, so that a held fill costs no cascade on later ticks.
Read after the tick (#3318 until #3912), the list missed the fill, and the
children kept the last sample before the end.

A sample the cascade itself starts, ends or replaces is not one it saw. The
sync after it asks `animated_cascade_stale`, which puts such a node on
`Animations::animated_recascade`, and `resolve_layout` cascades those again
in the same frame — so the frame a `color` transition starts in hands its
children the *start* colour, not one frame of the end colour. Stale means the
**set** of samples, or any value in it, differs from what the node was cascaded
with. Those samples are kept beside its rules-only style (`Node::base_style`,
a `BaseStyle`) with the time they were taken, and the question is asked for
that same time, so that time going by between the cascade and the sync is no
difference and a running animation is still cascaded once a frame. Until #3917
only "has any" was compared with "was cascaded with any": beside a colour
animation, a `font-size` transition came and went unnoticed. Its children kept
the size of the cascade before, and one cancelled by `transition: none` left
the element itself at its last sample for good. The tick after used to cascade
such a node anyway; since #3344 a tick that moves nothing does not, so nothing
repairs a cascade this check misses.

That second cascade can owe a third: the value it hands down starts a child's
own transition or moves the base of its keyframes, and an animation that went
lets a transition start from its last value. `resolve_layout` repeats until
nothing is owed (`resolve_frame_styles`, at most `MAX_ANIMATED_RECASCADES`
times a frame). One repeat
is the common case; until #3917 it was also the limit, and what the second
cascade queued was dropped. The whole of it reads one time, and a node's
keyframe stops are brought to that time before its cascade samples them
(`rebase_stops_for_cascade`): an `em` stop beside an animated `font-size`
follows the clock, and would otherwise differ between the cascade and the sync
after it on every frame.

A first element child inserted under a held `color` sample makes it one the
cascade needs, and no tick would say so: the insertion queues the parent
(`note_animated_colour_insertion`).

A property that both an animation and a running transition drive takes the
animation's value, in the node's own `ComputedStyle` and in what its children
inherit (Chrome 159). Stylo's levels put transitions above animations, so
`cascade_samples` leaves such a transition out. The transition keeps its clock
under the animation, and the frame that ends an animation without a fill shows
it again where it has got to: its property stays in the diff that frame, which
otherwise leaves out what the ended animation drove (#783).

An element's own `!important` declaration wins over an animation (#3958), and
only the drawing of the sample knows it: the animation keeps its clock, its
entry in `active_animations` and what `values_at` answers. Each cascade of an
animated node asks Stylo's rule chain which properties its `!important` rules
hold (`get_properties_overriding_animations`, logical ones mapped to their
side) and keeps those the animation sets in `ActiveAnimation::overridden`
(`animation/important.rs`). **Everything that writes, inherits, draws or
schedules by a sample reads `applied_values_at` / `applies_any`, not
`values_at` / `animates_any`**, so such a sample costs no paint, no cascade and
no wake-up. Two questions still read the unfiltered pair, as Chrome 159 does: a
property an animation has a value for starts no transition, and a running one
stays hidden under it, though what shows is then the `!important` value and
not the animation's (`Animations::held_by_important`). So "transitions win over
`!important`" holds only where no animation has a value for the property. A
transition hidden that way, or behind the animation's own samples, shows again
on the frame the animation ends or goes; the style diff sees no change there, so
`assign_cascaded_style` applies the running transitions of a node that has an
animation (`has_animation`).

**A change of source needs a cascade when no sample is written for it.** A tick
writes samples; the own value is only in the cascade. Most changes of source
come with a cascade (a class, a pause, a new `animation-name`) or with a sample
to write (a plain animation's delay ends). An animation that ends without a fill
asks for one (`ended_animations`). The one left is a delay that ends over a
running transition of an `!important` property: from then on nothing writes the
property. So each cascade notes whether the animation hid transitions
(`ActiveAnimation::hid_transitions`), and `RinchDocument::tick_transitions`
restyles a node where that is no longer so
(`Animations::transition_sources_changed`). Until #3958's review the tick only
stopped writing, and the box kept the transition's last sample for good.

**A hidden transition draws no frame** (#3971).
`Animations::hidden_transitions` names those an animation has a value for,
`!important` or not. A transition tick does not write, judge or record them,
and what a tick owes for the properties it moves (text measure, cascade, inline
margins) leaves them out too (`HiddenTransitions::shown`). A hidden one asks for
a tick at its end only: that tick removes it and draws nothing. So a paused or
filling animation over a long transition lets the window sleep. What uncovers it
wakes the loop:
- the animation ends or its delay does: a boundary of its own schedule
  (`animation::schedule::next_change_ms`), and that very tick writes the
  transition's sample again;
- a cascade takes the animation away, replaces it or puts it back in its delay:
  the cascade writes the sample and `wake_for_shown_transitions` makes the next
  tick due now, since the last one looked no further than the transition's end.

An own value that changes under an animation retargets no transition, since the
animation decides the property before and after. `retarget_uncovered` does it
on the cascade that uncovers the transition, and writes the value the turned one
has then (a negative `transition-delay` starts it part of the way along);
without it the transition ran to the value given up and stayed there. That it
turns on this frame is rinch's choice: Chrome 159 waits for the element's next
style change, so for that while it still moves to the old value.

**`visibility` in `@keyframes`** (#3971) is `visible` strictly between two stops
of which one is `visible`, and any other pair flips half way, as in a
transition. Its sample is written past the cascade, so the hand-down of a
`visibility` transition (`propagate_inherited_visibility`, #759) serves it as
well: from the tick that changes it, and after each cascade from every node in
`Animations::visibility_animated` (`animation/visibility.rs`), which keeps a node
until the cascade after its animation went, so its own value is handed down too.
Hit testing, paint, focus and the Tab order read the resulting
`ComputedStyle::visibility`. A descendant with a `visibility` animation of its
own keeps its sample, and its implicit stops take the inherited, animated value.

**A node whose own `visibility` shows again hands it down** (#4018). Whether
children are cascaded is read from Stylo's styles (`child_cascade`), and those
know nothing of a `visibility` sample. So when what a node showed was a sample
(its own or an inherited one) and its cascade gives its own value again, Stylo
may find nothing changed while the children still show the sample.
`resolve_styles_recursive` compares the value shown with the cascaded one, puts
such a node on `Animations::visibility_moved_alone`, and the sync walks down from
it, unless it takes its value from a transition or an animation that still runs:
that one's own walk was there. Without it a transition cancelled by hiding its
panel, or a node given `visibility: visible` under a filled animation, left its
descendants wrong for good. The walk starts no transition below a box that is
`display: none`, or was until this pass.

**What a transition does when the value it inherits changes** (#3971, #3984).
One rule for every inherited property, css-transitions-1 §3's: a transition
compares its end value with the **after-change style**, in which nothing above
the node is on its way. What the node shows meanwhile is a sample; the two are
kept apart in `taffy_sync/after_change.rs`, and nothing else in the sync asks.
- *A value of the rules* (an ordinary restyle, the animation's end or removal, an
  ancestor's own `visibility` transition that flips) starts one, turns a running
  one, shortened if it goes back, or cancels it where it is already there.
- *A sample from an animation above*, its fill included, counts as no change
  (`Reference::Shown`): it starts none and leaves a running one its target and
  its clock.
- *A sample from a transition above* counts as the value that transition ends at
  (`Reference::Value`). A child that transitions the same property heads there
  once, from the first frame the one above has moved in, and turns when that one
  turns. One shorter than the parent's shows the parent's sample when it is over
  and sets out again from there.
- *The pass that starts the animation* compares with the value under it. Over a
  transition of the same node, what was inherited is that one's sample, and counts
  as no change (`HandedDown::Hidden`): a child half way goes on to its end (#4017).
- *A node restyled by itself under a sample that rests* (a fill, a pause) takes
  that sample as its new target.

`ActiveTransition::ends_at` keeps the newest sample; when the transition is over
the node shows that, not `to`. Without it a `Checkbox` (`transition: all 150ms`)
in a panel closed by a `visibility: hidden` animation shorter than that stayed
visible and clickable in the hidden panel.

`visibility` applies this in `propagate_inherited_visibility`, and in the cascade
by leaving this pass's new samples out (`TaffySyncPass::visibility_sampled`). For
`color`, `font-size` and SVG's paint properties, whose samples arrive through the
cascade, `RinchDocument::what_comes_from_above` tells a sample from a value of the rules:
- A node that only inherited (`Animations::recascaded`), with every transition it
  has to make on its way already, asks nothing and compares nothing
  (`FromAbove::Samples`). That is nearly every node on nearly every frame.
- Any other has the inherited properties replaced by what they count as. If one
  of its transitions could be about a value worked out from them (`em` lengths,
  `currentcolor`), its rules are cascaded once more with those values in place
  (`cascade_with_inherited`), so an `em` width goes to its final length and a
  `currentcolor` border to the final colour. A `color` the node does not
  transition itself counts as unchanged: a `currentcolor` border then follows
  the parent and starts nothing, as in Chrome.
- A border or background colour on its way *to* `currentcolor` under such a
  `color`, a sample of an animation or of a transition, has a moving target: each
  frame gives it the new colour and leaves its clock (`follow_colour`). Chrome does
  the same. It used to go to the colour of the frame it turned in, and jump at its end.
- A property counts as inherited only if no node between declares it, one that this
  pass merely recascaded included; and "no change" for a property with a transition
  of the node's own means where that one goes, never its value of the moment. Either
  mistake gives `currentcolor` and `em` values a half-way target, and a node with
  nothing but text keeps it for good, since the end of its `color` cascades nothing.
  A transition whose target is not what the cascade gave also notes that value, to
  leave the node at (`leave_at`).
  Under an *animation*, a `font-size` in `em` or `%` that a node had before too
  counts as inherited (`follows_parent`): it moves as the sample does. Taken for a
  change of the node's own, it stood still for the length of its transition and
  jumped, whenever the parent changed in something else (#4017).
  `once_all_is_over_a_document_shows_what_its_rules_give`
  (`sparse_tick_twin_3917_tests.rs`) compares the settled styles.
- An `em` length on a node that does not transition the `font-size` it inherits
  turns on each frame of a `font-size` transition above. Chrome does the same.

`rinch-bench`'s `transition_frames` keeps the cost: a frame over 500 text rows
that transition the inherited `color` too takes a third fewer instructions than
when each of them turned on every frame.

All of it is Chrome 159's, but for one thing: when a sample *moves*, Chrome may
start a transition from the sample before back to the value under the animation.
So a child of a panel whose rules say `hidden` while it plays out from `visible`
hides its own 150 ms after the panel, and a child with a short `transition: color`
under a colour animation runs ahead to the value under it, jumps back when that
transition ends, and sets out again, until the animation is over. Rinch follows
the animation. Another difference: `transition: border-color` on a node whose own
`color` changes under a `currentcolor` border. Chrome sees one value,
`currentcolor`, and starts nothing; `ComputedStyle` holds the resolved colour, so
rinch transitions the border.

A change taken back while its transition waits out its delay moves nothing the
node shows, so the diff that starts and cancels transitions does not see it.
`add_retargeted` (`taffy_sync/transitions.rs`) adds the properties whose running
transition no longer ends at the after-change value (css-transitions-1 §3, item
4.1); without it the transition ran to the target taken back, for good.

A transition compares the lengths the **rules** give, before and after (#3919).
`ComputedStyle` holds the lengths at the animated `font-size`, so against it
every restyle of a `width: 6em` box with `transition: all` found a change, and
moved the box to the length at the size without the animation. A cascade that
replaces a `Node::base_style`, or gives a node its first, leaves the style of
before in `Animations::before_change`; `assign_cascaded_style` converts it,
puts the running transitions' values in it, and diffs that
(`before_change_style`). This is Chrome 159 (the numbers are in
`em_transition_beside_font_size_3919_tests.rs`), not the letter of
css-transitions-1, whose before- and after-change styles have the animations
in them: 6em → 8em beside an animated 30px runs 96px → 128px, at 16px, and the
tick that ends it queues the node, so that the box is at the animated size
(240px) from that frame on.

A `font-size` in `em` and a `color: currentcolor` in a keyframe are the
parent's, so `tick_animations` ticks ancestors first when any stop reads its
parent (#3914). `active_animations` is a hash map, and a child ticked before
its parent was written from the parent's last frame. The cascade of the same
frame put it right, at the cost of a pass for each level.

`RinchDocument::property_value` (`dom_impl/property_value.rs`, #3921) answers
for one property what the node's own value is, what it is now, and whether a
transition, an animation or one that is over decides it (`Own` under an
animation when an `!important` declaration wins over it). `current` is read from
`computed_style`, which layout and paint read (`animation::visible::presented`),
so it is the last frame's and never a second calculation; the table in
`dom_impl/property_value_tests.rs` has a row for every property in
`_ALL_ANIMATABLE`. `own` converts the rules' style (`Node::base_style`, else
Stylo's), except for the one value that does not pass through the cascade: an
inherited `visibility` during an ancestor's transition.

The inset fast path of `set_style` (`dom_impl/inline_style.rs`) writes an inset
to Stylo's style, `computed_style` and Taffy without a cascade
(`layout-and-style-invalidation.md`), so `base_style` keeps the old one and no
transition starts. It must decline whenever something needs those for an inset
(`insets_need_the_cascade`): a `transition` of one, a node with a `base_style`,
or `@keyframes` that move one. Without the second, a box dragged beside an
animated `font-size` slid back from where the drag began when a class added
`transition: left`.

`tests/it/animation_and_transition/sparse_tick_twin_3917_tests.rs` guards the
family: random scripts, on a document ticked every step, one ticked only when
due and one restyled at every step, must show the same.

Only what needs it: a `font-size` sample always, a `color` sample, or one of
SVG's inherited paint properties (`fill`, `stroke`, their opacities,
`stroke-width` and the dashes, #3308), only on a node with an element child
(a generated box included), or with a drawn border or outline, a background or a
shadow of its own that is `currentcolor` (`box_shows_own_colour`, #4017). A text child takes its
colour from its parent's `ComputedStyle` at paint, which the tick wrote
already, so a button whose text is its own pays no per-frame restyle. The
restyled children's colour change re-shapes nothing
(`colour_is_moving`, `layout-and-style-invalidation.md`).

The node's resolved `currentcolor` users follow the animated colour on such a
node, as in Chrome.

**Pending animations (#768).** A CSS animation starts at the first frame that
renders its element: `start_animations` mints one `pending`, it samples
t = 0 until then (`ActiveAnimation::elapsed_ms`), and `resolve_layout` starts
every pending one at its own time (`NodeTree::start_pending_animations`). See
`docs/src/architecture/rendering-pipeline.md`.


### An animation draws only what changes, and sleeps until it does (#3318)

A tick used to write every running animation's sample into `computed_style`,
mark its node dirty and ask the shell for a redraw, every turn of the loop,
however little it moved. rinchmon scrolls a 600-sample history graph with
`transform: translateX` at less than a device pixel a second, and rinch painted
it 142 times a second on a 144 Hz display.

Now `animation::tick` (`tick_node`) compares each running sample against the
value the node **presents** (`animation::visible::Judge::differs`, against what
`computed_style` holds, so motion below the threshold accumulates and nothing
drifts) and writes the node's samples only when one of them would be drawn
differently. A node it writes, or whose animation ended, goes into
`Animations::ticked`; one it does not is left untouched: no `PAINT` or
`LAYOUT` flag, no `region_generation` bump, no text re-measure, no inherited
re-cascade. Paused samples and the settled fill are constant and are still
re-applied quietly, as before; a tick that rebased a node's stops or wrote a
finishing fill always draws.

What "drawn differently" means, per family (the module doc of
`animation/visible.rs` has the reasoning):

| family | judged |
|---|---|
| colours (incl. SVG `fill`/`stroke` colours) | RGBA8, exactly (interpolation already rounds to it) |
| `opacity`, `fill-opacity`, `stroke-opacity` | the alpha rounded to 8 bits |
| `transform` (outside an `<svg>`) | the composed matrix, as paint composes it (`paint::compose_transform_parts`), by how far it moves the box's corners and, when the linear part changes, any point within a viewport's diagonal of the origin, in device px with every ancestor's stretch and the display scale applied; under the tolerance is the same frame |
| box lengths (width, height, padding, margins, border widths, radii, background position) | the change, a percentage resolved against the larger of the node's and its parent's box, in device px, against the same tolerance |
| SVG lengths inside an `<svg>`: `stroke-width`, `stroke-dashoffset`, `cx`, `cy`, `r`, `rx`, `ry`, `x`, `y`, a shape's `width`/`height` (#3344) | the change in user units, times the largest stretch of the map from the element's user space to its `<svg>`'s box (`paint::svg::user_units`: the `viewBox` and every `transform` from the `<svg>` down, the element's own included), in device px with the `<svg>`'s ancestors' stretch and the display scale, against the same tolerance. A dash offset is in `pathLength` units, times the shape's real length over `pathLength`; a `stroke-width` change counts its miter tips (`stroke-miterlimit / 2` times the change). Exact when a percentage changes, for a `non-scaling-stroke`'s lengths, and when the map is not known (a nested `<svg>`; a `fill-box`/`stroke-box` transform on the element or a group above it, whose origin moves with the geometry) |
| `font-size`, `visibility`, `stroke-dasharray` (a change of one entry moves the n-th dash by n times it), `d`, SVG non-colour paints, and a `transform` or any other length of an element inside an `<svg>` | exactly: any change is drawn |

The tolerance is `animation::visible::DEFAULT_TOLERANCE_PX`, a quarter of a
device pixel: the precision both renderers already place content at (four
horizontal glyph positions in the GPU glyph atlas, whole pixels for the
software renderer's glyphs, tiny-skia's four sub-samples a pixel). An app sets
another, or `0` for every change, with
`RinchDocument::set_animation_motion_tolerance`. Layout that multiplies a
length (an `aspect-ratio` child, a child sized at several hundred percent) can
show a change a little before the tolerance says, and transformed content
further than a viewport's diagonal from its origin is not looked at.

**When to come back.** After writing, the tick asks
`animation::schedule::next_change_ms` when the node next needs a tick, and keeps
the soonest over all nodes in `Animations::next_tick_due_ms`
(`RinchDocument::animation_next_tick_due_ms`). It samples ahead in steps of
`SCAN_STEP_MS` (a 240 Hz frame) for up to `SCAN_HORIZON_MS` (250 ms), merging
the node's animations last-writer-wins and asking the judge at each sample, so
every easing is exact (`steps()`, an overshooting `cubic-bezier`, `linear()`)
without solving any of them; each sample is a keyframe interpolation, no
restyle or paint. The answer is also never later than an animation's next
**boundary**: the end of its delay, of its iteration, of its active duration.
The tick at the end writes the fill or hands the cascaded values back
(#782, #783), and it happens on time though the frames before it drew nothing.
A pending animation (#768) answers the next step; paused and settled ones
answer nothing.

**The shell.** The `AboutToWait` arm dirties the scene and asks for a redraw
when the tick of animations or transitions drew (`RinchApp::animation_tick_drew`,
over `Animations::ticked` and `transitions_ticked`), not because one is
running. `RinchApp::animation_deadline` turns the due
time into an instant on rinch's clock, and the shells fold it into their timed
wake: the desktop's `tick_caret_blink` (`ControlFlow::WaitUntil`),
`RinchContext::next_wake`, and the Android loop's poll timeout. It is `None`
while the last tick drew: the redraw is presented and the turn after it ticks
again at the display's pace, so a fast animation still draws every frame and
no timer wakes the loop between vsyncs.

### Transitions are paced the same way (#3344)

Until #3344 transitions ticked and drew every frame while they ran. rinchmon's
dials ease a `pathLength="100"` dash's `stroke-dashoffset` for 250 ms on each
new value, once a second, and each ease drew about 35 frames at 144 Hz: 12.8 %
CPU for a value that moves its dash end a few pixels.

`transition::tick` (`tick_transitions`, moved out of `transition/mod.rs`) now
judges a node's samples as `animation::tick` does: the node's transitions are
sampled, and the samples are written only when one would be drawn differently
(`Judge::differs`) or a transition completed, all of the node's together, so
what a node shows is always one moment of its transitions. A node written goes
into `Animations::transitions_ticked`, the twin of `ticked`; the colour and
`font-size` re-cascade (`animated_recascade`) and the text re-measure are owed
only for those nodes. A transition that completes always writes its end value
(and `transform: none` back), so the end is exact.

After the node's tick, `transition::tick::next_change_ms` looks ahead with the
same sampler (`animation::schedule::first_change_ms`, `SCAN_STEP_MS` steps up
to `SCAN_HORIZON_MS`), bounded by each remaining transition's begin (the end of
its delay) and end, into `Animations::transitions_due_ms`.
`RinchDocument::animation_next_tick_due_ms` answers the sooner of it and the
animations' due time, so `RinchApp::animation_deadline` sleeps until a
transition's next visible change or its end, exactly as for an animation, and
the turn at the end draws it on time. The rate cap and the hidden-window pause
already held transitions back (`begin_animation_turn` gates both ticks); they
now also share the look-ahead: under a cap `change` is the look-ahead's answer,
not "now" for any running transition.

The judge's SVG rule is what makes the dial cheap: before #3344 every SVG
length was exact, so a dash that moved 0.01 px drew. The `<svg>`'s HTML
ancestors' stretch is the judge's `scale` as before; an SVG ancestor's
transform is left out of it (`is_svg_content`), since `user_units` composes it
with its origin and reference box as paint does.

Measured on the issue's dial (`ANIM_PROBE_DIAL=1 cargo run --release -p
anim-scroll-probe`), and pinned by
`crates/rinch/src/app/tests/transition_pacing_tests.rs`: see the PR (#3344's) for
the numbers.

Tests: `animation/visible_tests.rs` (the judge, per family, on both sides of
each threshold), `tests/it/animation_and_transition/animation_frame_skip_3318_tests.rs`
(skipping, the due time, the boundaries, tolerance `0`, the display scale),
`crates/rinch/src/app/tests/animation_clock_tests.rs` (no redraw and a deadline on
the shell's turns), and `perf_counter_baselines::animation::transform_animation_tick_below_the_tolerance`
(the skipped tick's whole frame).

### Hidden windows and the rate cap (#3328, #3329)

Both live in `crates/rinch/src/app/animation_clock.rs`, around the
`AboutToWait` arm's tick. `RinchApp::begin_animation_turn` decides whether this
turn may tick transitions and animations at all; a turn that may not clears
`Animations::ticked` so `animation_tick_drew` reads `false`.
`end_animation_turn` records the animation clock of a turn that drew, the
cap's last frame.

**Hidden** (`AnimationClockState::occluded` / `withdrawn`). The desktop shell
sets `occluded` from `WindowEvent::Occluded`, `withdrawn` from
`hide_window`/`show_window` (a show clears `occluded` too: the window gets a
new surface, whose state its first events report). Android sets `occluded`
on `TerminateWindow`/`InitWindow`; an embedder calls
`RinchContext::set_occluded`. A hidden window does not tick and
`animation_deadline` is `None`, so it holds no timed wake.

The timeline is **not** paused. Chrome keeps a hidden tab's document
timeline running and its animations jump forward when it is shown; rinch
does the same: the first tick after the show samples `animation_now_ms()` as
any tick does, which writes the current sample, or the fill and the
`Animations::ticked` entry of an animation that ended meanwhile, and
completes transitions. Rebasing start times (pausing) was rejected: it would
make a hidden window's state depend on how long it was hidden, which neither
the web nor CSS defines, and it would move `animationend`-time logic in apps
that read the clock. `set_animate_while_hidden(true)` is the escape hatch.

The `Occluded` events come from the winit fork (`rinch-3328-occluded`):
Wayland's `xdg_toplevel` `suspended` state, X11 `UnmapNotify`/`MapNotify`
besides `VisibilityNotify`, and Win32 `SIZE_MINIMIZED`. Upstream winit sends
none of these three.

**The cap** (`animation_policy::set_max_animation_rate`, a UI-thread
`Cell`, set from `App::max_animation_rate` at start). With a cap, a turn may
tick when `now >= last_frame + 1000 / hz`, or when an end is due
(`RinchDocument::animation_next_end_ms`: a pending animation, the end of a
finite run, of an infinite one with no duration, and every transition's end).
The deadline becomes `min(end, max(change, last_frame + interval))`, where
`change` is now when the tick drew, otherwise `animation_next_tick_due_ms`
(transitions' look-ahead included since #3344), and `None` once nothing runs.
A turn the cap held did not tick, so that look-ahead may predate an animation
or transition started or resumed since (`AnimationClockState::held_by_cap`):
with one running, `change` is then now as well, and the cap's next frame ticks it (review of #3328/#3329:
without this an animation started within one interval of a drawn frame had
no wake). The rate is the app's; `last_frame_ms` is each window's, so each
window is capped on its own. Without a cap nothing differs from #3318.

**The end of a transition asks for its frame.** `tick_transitions` returns
whether any transition is still running, so the tick that completed the last
one used to dirty the scene and ask for no redraw; a visible window's last
step hid it, a window shown after its transitions ended showed the start
value. The arm now asks for a redraw whenever the turn drew; since #3344 the
completing node is in `transitions_ticked`, which `animation_tick_drew` reads.

Tests: `crates/rinch/src/app/tests/animation_policy_tests.rs` (fake clock and fake
visibility: nothing ticks hidden, the catch-up frame, fills and transition
ends on show, the escape hatch, withdrawn windows, the cap's frame count, its
wake, ends on time, capped transitions, an animation started on a held turn,
invalid rates).
