# Overflow clipping, stacking contexts, hit testing

Read this page when your task touches: clip predicate/shape, clip chains, stacking order, transforms, hit cache, scroll offsets.

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

**A `0x0` box paints its descendants** (#1696): `paint_node` walks a box zero in both dimensions as it walks one zero in one (#142) — its origin, transform, opacity and stacking context are kept, its own inline content (text, atomic inlines such as an unpositioned `inline-block` marker) and its children are drawn, its own `overflow` clip is pushed, and only its background, border, shadow and outline are not drawn (nor is its colour-overlay `filter` approximation applied to what overflows it, #1701; a `filter` that moves pixels is, since its raster holds the whole subtree, #2719). It used to return without visiting the children, so a `0x0` stacking context (the `Editor` overlay slot) drew none of its descendants and a `0x0` box's in-flow content was never drawn; only a positioned descendant of a non-stacking `0x0` box, hoisted to an outer sequence, was. A `0x0` box that clips on both axes clips to nothing, so its subtree is not walked (`zero_clip_hides_subtree`) unless it is a stacking context holding a `position: fixed` descendant, or an absolute one it does not contain. `display: none` is decided by `display`, not size; an `<svg>` or `<img>` is not walked (`zero_box_paints_children`). Pins: `rinch-dom/tests/it/scroll_and_transforms/zero_box_descendants_1696_tests.rs`, `review_1699_probes.rs` (Chrome 155 ink counts), `rinch/src/app/tests/zero_box_overlay_1696_tests.rs`.

**`html { display: none }` hides the whole document** (#3500), as in Chrome.
Paint and hit testing start at `<body>`, whose own `display` is not `none`; what
hides it is the layout read-back, which zeroes a hidden subtree from `<html>`
down (`read_layout_results`, the zeroing #543 relies on), and the text leaves'
and damage owners' ancestor walks, which reach `<html>`. `<html>`'s Taffy style
never changes, so a restyle across `none` owes that read-back a layout nothing
else asks for: the style sync sets `layout_dirty` for it
(`style_resolution/taffy_sync/root_element.rs`). It used to leave every box in
place, painted and clickable. Pins: `root_element_viewport_3500_3501_tests.rs`
(rinch-dom), `html_root_viewport_3500_3501.rs` (rinch).

**Overflow clipping.** One predicate — `Node::clips_overflow()`, "either axis is
not `visible`, and the box is neither a non-atomic `display: inline` element nor
`display: contents`" (which generates no box to clip to, #1038) — and
one shape, `paint::clip_shape` (the rounded **padding** box, #536 — CSS clips
overflowing content to the padding edge, not the border box; `paint::
padding_box_insets`/`padding_box_radii` are the one place the four border
widths are measured and the radii reduced for it, and every cross-crate
consumer below asks one of those three functions rather than re-deriving the
inset).
Everything that needs either asks those: paint's clip bracket, its dirty-region
subtree prune, the layer-bounds walk, a hoisted entry's clip chain, hit
testing's `check_children` gate, and `RinchApp`'s two viewport clip walks.
(`creates_stacking_context` was on that list until stage B and is deliberately
not any more — see **Stacking contexts and the clip chain** below.) Those seven
sites held **four** different predicates before #324 stage A, and the
disagreement was real rather than cosmetic: paint, `layer_bounds` and
`creates_stacking_context` matched `overflow_y` against `Hidden | Scroll | Auto`
and so **missed `overflow: clip` entirely**, while hit testing clipped it —
content drawn and not clickable.

**But "this node clips, therefore a bracket is open" is no longer true** (card
K43). A Vello clip layer is two extra passes over the clipped area, paid whether
or not it removes a pixel, so `paint_node` may *decline* to push one for a box
that answers `clips_overflow` — when the clip covers the render target, or when
`layer_bounds::clip_cuts_nothing` says nothing inside reaches past it. Both cases
require **square corners**: a rounded clip cuts the corners of its own box, so a
subtree fitting the box does not mean the shape cuts nothing.

"Reaches past it" counts an inline element's background, not only the line boxes: an
IFC root's extent includes the rectangles `paint_inline_backgrounds` fills for
an inline element's background (`paint::text::backgrounds::inline_background_rects`, one
function for both), which reach past the line by the element's padding (#1762).
Before that, a clip was elided whenever the text alone fitted, so in a column of
identical `overflow: hidden` cells a padded pill was clipped only in the cells
whose height rounded below the line. It also counts what the root draws past
its unshifted line boxes otherwise (#1817): text `vertical-align` moves off its
line (#724; a shifted line is measured as its whole line box moved by the
shift), and a wavy underline's wave. All of it comes from one function,
`paint::text::inline_ink_past_lines`, which the damage ink reads too
(paint-and-damage.md, #1815). A shifted element's background and border move
with its text since #1817 (`InlineLayout::element_shift`: the shift of the
nearest element from the owner up whose `vertical-align` moved it, read from
`InlineVerticalAlignSpan::owner`, whose `shift_px` holds the shifts around it
added up, as parley places the text, since #1357); they stayed on the line
before. Those rectangles are scaled by the device
scale like the glyphs since #1762 (they were drawn in CSS px). Glyph ink past
the line box (an italic's overhang) is still not measured.

This weakens no answer above, and consumers must not assume it does — the
predicate and the shape are unchanged, and everything reasoning about *where
content ends up* (the clip chain, hit testing, `layer_bounds`' own intersection)
still applies the clip, because the elision only ever drops a restriction that
was already vacuous. What it breaks is the **reverse inference**, which is why
`paint_children_with_stacking` is *told* whether a bracket is open
(`clip_elided`) rather than deducing it. Anything new that needs to know must be
told too, not infer it from the predicate.

**Text is culled per line too** (#2314). The node cull above stops at a
node, and a long paragraph or `<pre>` is one: `paint::text::draw_text` asks
each line, once its glyphs are collected, whether it can reach
`text_line_cull_rect()` — inside `paint_document`, the window grown by the
ink margin, the open clips and the damage (`visible_paint_rect`); outside it
(a `paint_subtree`, the shell's tooltip) nothing is culled. Inside a `filter` that moves pixels (#2719) the rects `visible_paint_rect` reads are grown by the filter's reach while its raster is painted (`paint::filter::CullScope`), so a line whose ink misses the window but whose blur reaches it is drawn. A line whose box
meets that rect is drawn without more ado (drawing is never wrong, and that
spares every line on screen the measure); one whose box misses it is culled
only if its ink misses it too, and the ink is `line_ink_reaches`: each glyph at the place it is drawn (its run's baseline,
which holds a `vertical-align`, plus the glyph's own offset) with its face's
whole `head` bounding box around it (not the ascent, so `Ǻ` counts; a face
whose table cannot be read is taken as generous fixed bounds), at least the
run's ascent and descent, faux bold's stroke and an oblique's skew, the band
of each straight decoration (wherever its offset puts it), and the farthest
a relative inline element moves a glyph (`farthest_relative_move`), through
the pass's transform — so a `text-shadow` pass, whose transform holds its
offset, is culled where the shadow is — grown by two device px. A blurred
shadow's mask draws its copy in the mask's own pixels, so `draw_masked` culls
that copy against the mask (`with_text_cull_space`), the same lines for its
cache key and its raster. Wavy underlines are drawn apart and not culled. A
skipped line is `text_lines_culled`. Pins:
`crates/rinch-dom/tests/it/clip_damage_and_culling/text_line_cull_2314_tests.rs` (pixels with and
without the cull, `set_text_line_cull`), and the
`a_long_paragraph_in_a_scroller_draws_only_its_visible_lines` scenario
(3089 → 520 atlas lookups).

**The clips the painter has open are a cull** (#910). `paint_document` and
`paint_subtree` wrap the painter in `ClipTrackingPainter`, which mirrors every
`push_clip` / `push_layer` / `pop_layer` onto a stack of cull rects (each
clip's transformed bounding box grown by `INK_MARGIN_CSS_PX`), and
`intersects_dirty_region` tests against its top as well as the damage and the
window. Mirroring the painter rather than the call sites is what keeps it
exact: a hoisted entry's clip chain, the #545 lift around a `position: fixed`
entry and an elided bracket are whatever the painter was told. A box the cull
would draw nothing for is dismissed by its parent's loop
(`paints_nothing_without_visit`) without entering `paint_node`, so a 500-row
scroller costs its ~20 visible rows. Since #1719 that question is bounded by a
count of nodes (`PAINTS_NOTHING_BUDGET`, 128 per question), not a depth of 3,
which a `Tree` row (`li > content > icon > svg > path`) and every open folder
around it exceeded; it looks through a `display: contents` wrapper (rsx's
`for`/`if`/reactive text) instead of answering "visit"; a box with no area
and nothing to walk answers "paints nothing", as `paint_node` returns for one;
and a **stacking-context** entry outside the cull is answered by the walk
`paint_node` would make (`subtree_is_entirely_outside`), so rows that are
stacking contexts, and `z-index` children of hoisted `position: relative`
rows, are culled too. A box with nothing in its box tree builds no paint
sequence. Pins: `rinch-dom/tests/it/clip_damage_and_culling/positioned_row_cull_1719_tests.rs` (pixels
against an oracle, scrolled four ways, full and partial repaints),
`perf_regression_scenarios::*rows_paint_the_rows_on_screen`,
`perf_regression_tests::scroll::a_scrolled_open_tree_paints_the_rows_on_screen` (the
real `Tree`, 363 open rows: 604 → 172 visits). The ink margin is the window cull's
policy, with its known loss: ink cast more than 64 CSS px from a box that sits
outside a clip is not drawn back into it.

`clip` is the only value that ever reached that gap, and that is measured rather
than reasoned: css-overflow-3 §3 makes a `visible` compute to `auto` when the
other axis is neither `visible` nor `clip`, Stylo's style adjuster implements
it, so `overflow-x: hidden; overflow-y: visible` is **unreachable** — pinned in
`crates/rinch-dom/tests/it/clip_damage_and_culling/clip_predicate_tests.rs`, which is also what fails if a
Stylo bump ever changes that. `clip` beside `visible` is the pair the spec
allows, so it stays asymmetric.

One deviation from CSS remains **in the predicate and the shape** — this is not
an inventory of everything rinch gets wrong about `overflow`, which also covers
scrolling, `text-overflow` and scrollbars. rinch clips both axes with one rect,
so `overflow-x: clip; overflow-y: visible` clips vertically too (#535).

**#536 is fixed: the rect is the padding box**, not the border box. A clipping
container with a non-zero `border-width` used to let its content paint over its
own border — border paints *before* the clip bracket opens
(`paint_borders`, then `push_clip`, then children), so nothing else caught it.
With no border the two boxes coincide, which is every clipping box in the
component library, so this was correctness debt rather than a live visual bug
until something actually set a border. `paint::padding_box_insets(node)`
returns `(left, top, right, bottom)` in logical px, clamped so a border wider
than the box cannot invert the rect; `paint::padding_box_radii(node, scale)` is
`border_radii` with each corner's horizontal radius reduced by the left or
right border width and its vertical radius by the top or bottom one
(css-backgrounds-3 §5.5; it took the *average* of the two widths off one
circular radius until #977). **The radii are a `paint::radii::BorderRadii`**
(#977): each corner a `(horizontal, vertical)` pair, a percentage resolved per
axis (width for the horizontal radius, height for the vertical), a corner
square when either radius is zero, and all eight scaled by CSS's overlap
factor `min(Lᵢ / Sᵢ)` when the radii along a side add up to more than it
(`border-radius: 100px 0 0 0` on 200x60 is a 60px corner; kurbo's per-corner
clamp to half the shorter side drew 30). `ComputedStyle` carries the vertical
radii as `border_radius_*_y` beside the horizontal `border_radius_*`, and a
`border-radius` transition moves both (`AnimatableValue::CornerRadius`).
`BorderRadii::shape(rect)` is what every rounded box is drawn and clipped
with — a kurbo `RoundedRect` when the corners are circular and fit in half the
shorter side (the same shape every correct box had before; a solid rounded
border's pixels still move, see below), a `BezPath` of elliptical arcs
otherwise. Background, clip (and a hoisted entry's clip chain), filter
overlays, the uniform and per-side borders, the outline and the outer and
inset shadows use it; a solid rounded uniform border is now filled as the ring
between the border-box and padding-box shapes (it was a centre-line stroke
with the outer radius, half a width too round). Still circular: the
compositor's viewport-hole mask (`viewport_rect_with_radius`, each corner its
smaller radius), an inline element's background (`border-top-left-radius`'s
horizontal radius only), and hit testing, which ignores radii altogether
(#1639). Every consumer of the shape
agrees: `clip_shape` itself, `layer_bounds`' children-clip intersection and the
`covers_target`/`clip_cuts_nothing` elision check in `paint_node` (both now
read `clip`'s own rect rather than the node's plain border-box `rect`), hit
testing's `check_children` gate (reads `padding_box_insets` directly, in
`crates/rinch/src/app/hit_testing/walk.rs` — a click on a clipping container's own
border strip resolves to the container, never to content that paint no longer
draws there), `RinchApp::viewport_rect_with_radius`/`viewport_clip_rect` (the
`GameViewport`/video compositor hole, inset and its radii reduced the same
way), and `paint::clip_chain_bounds` (#909's damage clip chain, below —
`padding_box_insets_for_size` is the one difference from every other caller:
a damage-chain ancestor can be asked about its *painted* (`Frame::Painted`,
`prev_layout`) size rather than its current `node.layout`, and the border
widths — read from current computed style either way, since nothing records
a painted one — have to clamp against whichever size is actually in use).

A third one is gone: **clipping no longer forms a stacking context** — see
**Stacking contexts and the clip chain** below.

**A non-atomic `display: inline` element never clips** (#591 PR 1), whatever its
`overflow` computes to — `overflow` applies to block, flex and grid containers
(css-overflow-3 §3), and an inline *box* is none of those; an `inline-block` is a
block container and still clips. So does a **replaced element or form control at
`display: inline`** (`<img>`, `<svg>`, `<input>`, `<button>`, …): it is an atomic
inline whatever its `display` says, as in Chrome, and its `display_mode` is
`InlineBlock` (`node::is_atomic_at_display_inline`, #1089 — it used to be a flowed
inline with a `0x0` box). The same rule covers `video`, `canvas`, `iframe`, `meter`
and `progress`, which the UA sheet leaves `display: inline`, so their **default**
rendering changed too: an atomic box. `canvas`, `video` and `iframe` take Chrome's
**300x150** default object size (a canvas's own `width`/`height` attributes, with
their aspect ratio), are not stretched by a block container (Taffy's
`item_is_replaced`), and lay out no fallback content (`replaced.rs`, #1173; nor by a grid,
whose `normal` is `start` for them, #1280, #2700). Their element children — and an `<input>`'s or `<textarea>`'s —
are `display: none !important` by the UA sheet, and the element is always a hollow
IFC root, so no child is laid out, painted or hit and none takes the element's
measure away (#1178, #1288); its own `flex`/`grid` is laid out as block
(`replaced::ignores_inner_display`). Chrome lets canvas fallback content take Tab
focus; rinch does not (#1294); `meter` and `progress` still have no default
size and lay out their fallback content. The predicate says so, not `clip_shape`, so the
bracket, the chain, hit testing's gate and the dirty-region prune all agree. The
rinch-specific reason it had to be said: a *flowed* inline element owns no box
(`Node::is_flowed_inline_element` — its `layout` is zeroed and `E ghost box`
enforces that), so a clip derived from it was a `0x0` rect that the stacking
collector pushed onto the chain of a positioned box hoisted out from under it
whose entry carries the live chain — a `relative` box, or an `absolute` whose
containing block is the span itself; an `absolute` truncated at a containing
block above the span (#591's own child) and a `fixed` box never carried it. An
`inline-block` button inside an `overflow: hidden` span could not be tapped. **The
guard is deliberately wider than the boxless set**: a split inline and an
*unmarked* inline element — one no IFC has claimed, which therefore keeps a real
Taffy box — are inline boxes too, and `overflow` applies to neither — narrowing
the guard to the flowed predicate silently restores the clip on both. The
unmarked case used to be produced by the inner `<span>` of a re-measured
`inline-block` (#630); since #592 an `inline-block` is a block container and that
span is its IFC content with a `0x0` box. A second route — an inline flex or
grid item behind a `display: contents` wrapper, which rinch did not blockify —
was reachable from ordinary markup until #998 closed it; no route but
construction in a fixture is known now. A future component that puts `overflow: hidden` on an inline-level
element loses its clip silently, exactly as in a browser; there is no warning.
An inline element with `overflow: auto` is still found as a *scroll container*
(those walks read `overflow` against `Scroll | Auto` directly) while clipping
nothing — pre-existing, and no ink is at stake on a `0x0` box.

Anything new that asks "does this clip" must call the predicate, not re-derive
it. Code looking for the nearest *scroll* container (sticky positioning, wheel
routing, the scrollbar overlays) wants a different question and must not borrow
this one: `visible` and `clip` are the two non-scrollable values and only one of
them clips. That question is `Node::scrolls_y()` / `scrolls_x()`.

**Stacking contexts and the clip chain.** `Node::creates_stacking_context()`
answers: a positioned box with an explicit `z-index`, `position: fixed` or
`sticky` whatever the `z-index`, `opacity < 1`, a `mask-image` with a gradient
or `url()` layer (#1798, #2099), a `transform` other than `none`
— an identity such as `translateX(0)` included (#415, `Node::has_transform`).
**None of them on a `display: contents` element** (#1038): it generates no box,
so it is neither a stacking context nor a positioned layer (`is_positioned_z_auto`),
its `opacity`/`transform` do not reach its children and its `z-index` scopes
nothing (all measured in Chrome 153). **Nor does a `transform` on a non-atomic
`display: inline` element** (#1080, CSS Transforms 1 §1): a plain span is not
transformable, so it is no stacking context and no containing block, and its
transform moves nothing — the same set `clips_overflow` excludes. The computed
value is kept (Chrome's `getComputedStyle` reports the matrix); every consumer
of the *effect* asks a `Node` method, not the raw value: both predicates ask
`Node::has_transform()` (not `none`, #415), and `paint::compose_node_transform`,
`PaintedState`, hit testing's inverse and its subtree prune ask
`Node::has_applied_transform()` (a non-identity matrix). The one reader
left on the raw value is the hit cache's `HitStyleKey::transformed`
(`!transform.is_none`), which sees only `ComputedStyle`; on such a span it only
costs an extra (harmless) cache invalidation when the transform toggles. Where a box is *anchored* depends on the
same fact, so every coordinate walk that can meet a contents node asks
`Node::box_position()` — the computed `position`, `static` for `display:
contents` — not `computed_style.position` (the readers left on the raw value are
ones a contents node never reaches: a stacking entry, a `0x0`-guarded layout
patch, the scroll-extent predicate behind the contents splice): a
`display: contents; position: fixed` wrapper's `0,0` layout used to be read as
a viewport position, and the walks that stop at a fixed ancestor
(`position_and_transform_in`, hit testing's `descend`, the damage clip chain,
`layer_bounds`) put its subtree at the window's origin. And it is no **scroll
container**: every scroll finder asks `Node::scrolls_y()` / `scrolls_x()`
(`overflow` `auto | scroll` on an element that generates a box) — the wheel's
finders, the scrollbar geometry, scroll-into-view and `scroll_to_fraction`,
`clamp_scroll_offsets`; the sticky walk skips a contents ancestor. A finder that
picked a `contents; overflow: auto` wrapper wrote a `scroll_offset` onto a
box-less node, so nothing on screen moved and `compute_absolute_position` did.

That is **not** the whole CSS list, and the shortfall is not only about what
`ComputedStyle` can hold. `clip-path`, `isolation`, `mix-blend-mode`,
`contain: paint` and `will-change` are absent from `ComputedStyle` altogether
and need new style plumbing per property — tracked separately from #542 (below),
which closed the two creators that needed none.

**#542 (closed): two creators were representable and simply missing, and now
aren't.**

- a non-`none` **`filter`** (CSS Filter Effects §2.1). #542 asked four colour
  scalars, so `filter: brightness(1)` and a `blur()`-only list were missed;
  since #2719 `ComputedStyle` keeps the whole list and `Node::has_filter()`
  (cached at cascade time in `filter_creates_stacking_context`) answers `true`
  for any non-`none` `filter` or `backdrop-filter`, as Chrome does. The same
  bit makes the box a containing block for absolute and fixed descendants.
- a **flex or grid item with a `z-index`** other than `auto`, even at
  `position: static` (css-flexbox-1 §5.4, css-grid-1 §6) — the `z_index` was
  already in `ComputedStyle`, but the item's own style can't answer "is my
  layout parent a flex/grid container". `Node::is_flex_or_grid_item: Cell<bool>`
  carries that fact, set at every cascade of the node
  (`style_resolution/resolve.rs`, and the pseudo-element cascade in
  `style_resolution/pseudo.rs`) from the same `layout_parent_style` Stylo's own
  adjuster blockifies against (#998's "layout parent": skips a
  `display: contents` wrapper to the nearest real ancestor) — so it tracks
  blockification for free, since a container's `display` moving to/from
  flex/grid already re-cascades its children (`child_cascade` follows a
  `display` change).

**#415** was the related one, in this same function and the same class, and is
closed: a `transform` that composes to the identity (`translateX(0)`,
`rotate(0deg)`, `scale(1)`) is a stacking context and an absolute containing
block, because CSS keys both on the computed value not being `none`
(`TransformValue::is_none`, read through `Node::has_transform`). The
paint and hit-test fast paths still ask the other question —
`Node::has_applied_transform`, a non-identity matrix — so an identity
transform creates the context without paying a transform at paint. A
transition or animation frame is never `none` (`AnimatableTransform::to_style`),
so an element is a stacking context for the whole run; a transition that
*finishes* at `none` writes `none` and stops being one, and the document's tick
re-syncs the absolute descendants it stopped containing
(`tests/it/scroll_and_transforms/identity_transform_tests.rs`, each fixture against Chrome 153). An
identity transform against `none` (`rotate(0deg)` → `none` and back) starts a
run under a declared transition, as in Chrome, so the context is held for the
run (#2724; it used to start none, `lists_equivalent` comparing the lists after
padding `none` to the identity). (An animation with no fill that finishes used to
keep its last sample, and so stay a context; since #783 its finishing tick
restyles the node, and the cascade's own flip re-sync releases the absolute
descendants.) The `HitStyleKey` keys
`is_none`, not identity.

**A `GameViewport` is the base layer at its place in paint order** (#1866). What paints
before the viewport (ancestor backgrounds, an earlier or lower-`z-index` sibling) does not show
inside its box; what paints after it (a later sibling, a higher `z-index`, a hoisted popup)
covers it; the box is clipped by the viewport's own clip chain and moved by its transform. On
the GPU window and the embed overlay paint splits the viewport out there as a base slice and the
split compositor replaces what is beneath it; elsewhere (software, `RinchContext::scene()`, a
refused split) paint erases the box in the scene. A group the viewport sits in breaks the rule —
`opacity < 1`, `mask-image` or `filter` on an ancestor (or the viewport), whose layer is
composited over what is beneath it — and on the GPU it refuses the split (the frame falls back
to the layered path); a debug build says so once per viewport. In the layered fallback the
compositor's hole mask (`viewport_rect_with_radius`, above) rounds the *layer* by a clipping
ancestor's radius, and the viewport's own radius is the erase's.
Detail: `paint-and-damage.md`, "Viewport holes".

**An identity transform costs what any stacking context costs**, the same as
`opacity: 0.99`: it is hoisted, and until #1719 neither the off-screen paint
cull nor hit testing's flow-extent prune skipped one — 300 rows in a 400px
scroller cost `PaintNodesVisited` 24 → 303 and `StackingOrderBuilds` 2 → 313
on a wheel notch, `HitTestNodesVisited` 4 → 285 on a warm pointer move,
against the `transform: none` twin. #1719 culls and prunes such rows (24, 2,
2: `perf_regression_tests::stacking_contexts::identity_transform_rows_cost_what_any_stacking_context_costs`);
a stacking context whose subtree hoists something, or a non-identity
transform (inverted on entry), is still entered by the hit test. So a component's
resting state says `transform: none`, not `scale(1)` / `translateY(0)` /
`rotate(0deg)`: `Checkbox`'s icon, `Radio`'s dot, `Slider`'s label and
`Select`'s chevron were changed for it (`none` interpolates with the other
state's function as the identity does, in rinch and in Chrome 153, so the
transition is the same; 300 checked checkboxes went back from 603 to 303 nodes
per warm move). `none` ↔ `rotate(0deg)` starts an invisible run, as in Chrome
(#2724).

Stage B slightly **widened** that exposure rather than leaving it untouched: a
box declaring **both** a filter (or a static flex/grid item's `z-index`) and a
clipping `overflow` used to get a stacking context by accident through the
`overflow` arm, and lost it when that arm went — its clipping survived (the
chain carries that) but its ordering did not. #542 closes that: such a box now
gets a real stacking context from its own declared creator, so the ordering is
correct again rather than merely latent. (Neither was folded into stage B
itself, because adding a creator changes which boxes hoist — the axis stage B
was re-founding — and landing both at once with the rest of that change would
have made a regression impossible to attribute.)

**`overflow` is not on that list** (#324 stage B). It used to be, so that a
descendant hoisted to an ancestor's paint sequence stayed inside the bracket
paint opened around it — clipping was made a stacking question because the clip
was implemented as a per-sequence bracket. That cost the same user-visible bug
twice, because it made rinch compare two `z-index` values from different
stacking contexts, which CSS never does: #317's `DropdownMenu`/`Select`
backdrops and #534's menu-bar overlay, each worked around by respelling a
`fixed` overlay as `absolute`, and each reverted in stage C.

Clipping is decoupled from stacking now. Every hoisted
`stacking::PaintEntry` carries a **clip chain** — the clipping ancestors between
it and the collecting root, as a `ClipSpan` into `PaintOrder::clips` — and its
consumer re-applies them: `paint_children_with_stacking` pushes them around the
entry, `hit_test_node` rejects a probe point outside them. Four rules make it
correct, and each has a fixture in
`crates/rinch-dom/tests/it/clip_damage_and_culling/clip_chain_tests.rs`:

- **A link's rect is the clipping box's own `clip_shape`, at its PRE-scroll
  painted origin.** A container's box does not move when its content scrolls.
  Invisible at scroll offset 0, which is why every fixture is scrolled.
- **`position: absolute` truncates its chain at its containing block.** CSS does
  not clip an absolute by an `overflow` ancestor below its containing block, so
  `descend` tracks `live.len()` as of the nearest
  `establishes_abs_containing_block()` and an absolute entry takes only that
  prefix. This is also what keeps #204's initial-containing-block correction
  correct. `position: fixed` takes an **empty** chain; everything else takes the
  whole one — an in-flow or `relative` box is clipped by every clipping
  ancestor, containing block or not.
- **The collecting root's own clip is in no chain.** Paint opens that bracket
  before it walks the sequence, and hit testing gates the whole walk on it —
  **except around a `position: fixed` entry** (#545), which the root does not
  contain: paint lifts the bracket for the length of that entry and puts the very
  same shape back, and hit testing exempts it from the bounds gate per entry.
  That was stage B's documented "Known gap", and #545 is what made it live.
  **And every clip above the root too (#549).** The chain on the *root's own*
  entry, in whatever sequence hoisted the root, is pushed around the root's
  whole subtree, so lifting the root's bracket alone left `plain clipper >
  stacking context > fixed` cut to the clipper, where Chrome 155 paints and
  hits the fixed box. Paint now lifts every clip the painter has open down to
  the fixed box's containing block: `ClipTrackingPainter` mirrors each layer it
  forwards onto `OPEN_LAYERS` (beside `CLIP_CULL`, #910), paint records a
  floor (`FIXED_FLOOR`) when it enters a box that contains fixed descendants
  (`paint::contains_fixed_descendants`: a fixed containing block, or a
  `mask-image`), and `paint_sequence_entry`'s `LiftedClips` lifts every clip
  from the lowest one above that floor, paints the entry, and puts them back.
  **How it lifts depends on the painter** (`Painter::lift_clips`). The software
  painter lifts them **in place**: it draws with the mask in force below the
  lowest lifted clip, moved out of that clip's saved state for the length of
  the entry and back after it, and every layer among them, an opacity group
  included, stays open and is drawn into. Nothing is popped, pushed or
  rasterised again, so the lift costs nothing whatever the clips are, and the
  floor is raised to the top of the stack meanwhile so a fixed box inside the
  fixed box lifts only what was opened since. `ClipTrackingPainter` pushes the
  cull of the layers below the lifted ones (`None` when its stack does not
  reach them, a filter raster's) as an entry of its own for the length of the
  lift. A painter that cannot (Vello: a clip there is a layer in the scene's
  nesting) has them popped, from that lowest clip up, the non-clip layers
  among them pushed back, and the exact stack restored after the entry. A
  fixed containing block is never under a lifted entry: a fixed box below one
  reads `absolute` (`Node::box_position`, #1372) and is clipped as an absolute
  box is, and its floor is taken in `paint_children_with_stacking`, after its
  bracket is pushed (`paint::clips_fixed_descendants`), which keeps that so. A masked box is not a containing block
  (Chrome 155 draws a fixed descendant over the masked box's border, outside
  its padding box): its floor is taken in `paint_node` before its own bracket,
  so the mask's border-box clip stays and its `overflow` is escaped. The
  common case is the old one: the root's bracket on top, popped and pushed back
  alone.
  **Group opacity is kept whole.** An ancestor context's `opacity` applies to
  a fixed descendant, and the fixed box is composited into that group with the
  rest of the context. Popping a clip that sits *under* the group's layer
  would composite the group early and split it into groups before and after
  the fixed box, double-fading wherever two of them overlap — anywhere in the
  context, not only near the fixed box (#2057's review: `(113,63,163)` where
  Chrome draws `(128,128,228)`). Lifted in place, the group is never popped,
  so nothing more is needed on the software painter. Elsewhere a stacking
  context that holds a fixed box that draws (`holds_painted_escaping_fixed`, a
  second per-generation bit in the hit cache; a fixed box at `opacity: 0` or a
  hidden leaf does not count) opens its layer *under* the escapable clips on
  top of the stack: it pops them, pushes its layer, pushes them back
  (`GroupLayer`), and undoes the same around its pop. Clip coverage scales
  what it clips and compositing a group is linear in its content's coverage,
  so the picture is the same; the lift then pops only clips. A non-clip layer
  opened any other way that ends up above a lifted clip is still popped and
  re-pushed there, which splits that layer; no paint path opens one between a
  floor and a fixed entry today. Measured against Chrome 155
  (`fixed_escape_549_tests`: the split case, a fixed popover in a fading card
  in a scroller, a modal fading in), within one level; every fixture there is
  painted both ways (the software painter, and the same through a wrapper
  that cannot lift, `NoLift`) and the two must agree within two levels.
  **Invisible fixed boxes are culled before the lift**: the ordinary cull
  answers `false` for a fixed entry, and the popping lift re-pushes every clip
  it pops. An entry that draws nothing (`opacity: 0`, a hidden leaf) or lies
  outside the damage and the window (`subtree_is_entirely_outside`, against
  the region without the clips it escapes) is skipped before anything is
  lifted. The sinking is decided from style alone, so a fixed box parked off
  the window still has its context's layer sunk on Vello's route
  (`a_fixed_box_that_draws_nothing_lifts_no_clip` pins the counts: no mask on
  the software painter for any of them; 9 for one that draws and 6 for one off
  the window through `NoLift`). **The group's layer composites where it was
  drawn**: the software painter keeps a layer's drawn area as up to four
  disjoint rects (`Touched`), not one bounding rect, so a card's group holding
  a fixed box at the far end of the window composites the card and the box
  (#2057's cost: `fixed_under_clips.open_far` was 105M instructions, 5.6x
  `none`, now 1.06x).
  Hit testing carries the same fact down as `hit_test_node`'s `clipped` flag —
  "the probe is outside a clip a fixed descendant escapes" — which a fixed
  entry clears, a containing box turns into a miss, and which only stacking
  contexts holding such a box are entered under (`paint::holds_escaping_fixed`,
  a per-generation bit in the hit cache); a transformed or filtered root a
  probe misses has its sequence skipped whole, fixed entries included. Under a
  transformed, filtered or masked ancestor the clips above it still apply, and
  under a transformed or filtered one its own clip as well, as in Chrome —
  rinch still *places* the box against the viewport there (#1372).
  `contain: paint`, `will-change: transform` and `clip-path` are not modelled
  by rinch at all (no computed style), so they are no floor: Chrome keeps the
  clips around a fixed box under one, rinch escapes them. Pins:
  `rinch-dom/tests/it/positioning/fixed_escape_549_tests.rs` (pixels),
  `rinch/src/app/fixed_escape_hit_549_tests.rs`, `damage_clip_chain_tests`'
  `a_fixed_box_under_a_context_inside_a_clipper_is_damaged_outside_it`, and
  `rinch/tests/it/gpu_fixed_escape_549.rs` (Vello, `test-gpu`), and
  `split_runtime_1865_tests`'
  `gpu_split_runtime_a_fixed_box_escapes_a_clip_around_a_split_surface` (a
  GPU surface beside or inside the fixed box still splits). An absolute box
  has the same escape for the clips above its containing block's descendants
  — below. A third consumer has to know the same thing from the other
  side: `paint::layer_bounds` walks the tree rather than the sequence, so it sees
  clippers a fixed descendant escapes, and its `Extent::Escapes` case stops one
  narrowing a translucent layer to less than it paints — which tiny-skia ignores
  and Vello enforces, i.e. a software/GPU divergence no pixel test can see.
  **`position: absolute` has the same hole and it is NOT handled for the two
  *bounds* callers** (#550), but it is a *different shape*. `Collector::span`
  truncates an absolute's chain at its containing block (`Absolute =>
  self.cb_depth`, set at **any** `establishes_abs_containing_block()` ancestor —
  any non-`static` position or a transform on a box that is not
  `display: contents`, #994), so it escapes the clippers *below*
  that block while staying clipped by the ones above. `opacity_layer_bounds` and
  `clip_cuts_nothing` narrow it at **every** clipping ancestor regardless, so a
  layer holding one can come back too small with the same GPU-only symptom. It
  needs a **partial** escape, which `Escapes` cannot express — that is why only
  the `fixed` case is covered there, and it is pre-existing rather than something
  #204 introduced. The module's **third** caller,
  `subtree_is_entirely_outside` (the off-window cull, #562), does **not** accept
  that hole and does not close it either: it answers `Escapes` for an absolute
  whenever a clipping ancestor below the walk root sits below the containing
  block, which is whole-escape where partial would be exact — conservative in the
  direction that costs an unpruned subtree rather than a deleted box. Since
  #2815 it does so at the root too: an absolute whose containing block is above
  the root escapes the root's own clip and the clips paint has open around the
  root that belong to that block's descendants, so a root that is no containing
  block, holds such a box (`holds_escaping_absolute`) and clips, or has such a
  clip open (`open_clips_an_absolute_escapes`), answers `Escapes`
  (`offscreen_cull_tests::a_clipping_non_containing_block_root_keeps_an_escaping_absolute`;
  a root that is the containing block still prunes,
  `a_clipping_containing_block_root_still_prunes`). The two bounds callers do
  not narrow a root by its own clip when it holds such a box, the one case of
  #550 the lift made reachable at the root. The asymmetry is
  deliberate: a bounds under-measure costs content on the Vello path only, a
  cull under-measure costs it on every path. `paint/layer_bounds/mod.rs`'s module doc names
  all of this explicitly; read it before touching this.
- **An absolute whose containing block is above the collecting root escapes
  the clips above the root too (#2815)** — the root's own bracket, and the
  chains of the contexts the root was hoisted through — as far down as its
  containing block's descendants' clips go. Under `containing block > clipper
  > opacity context > absolute` the clipper is pushed around the context's
  whole subtree, and the absolute was cut to it; Chrome 158 paints it whole,
  and an `opacity: 0.5; overflow: hidden` context that is no containing block
  does not clip it either (`stacking.rs`'s old "Known gap"). Paint tags every
  `overflow` clip it pushes (a bracket, or a chain link, `ClipRect::owner`)
  with its box on `OPEN_LAYERS` (`push_box_clip`), and
  `paint_sequence_entry` asks `absolute_containing_block_above` of each
  absolute entry: when the block is above the root, `LiftedClips::lift_absolute`
  lifts the run of clips on top of the stack, above `FIXED_FLOOR`, owned by
  the block's descendants — a suffix, stopping at the first clip that is the
  block's, an ancestor's or a mask's — by the same two routes a fixed entry's
  lift takes (in place on the software painter, popped on Vello), before the
  entry's cull, which then reads what the box paints under. A translucent
  context holding such a box (`holds_escaping_absolute`, memoised in the hit
  cache) sinks its group under the escapable clips on the popping route, as
  for a fixed box. A fixed box contained by a transformed ancestor reads
  `absolute` and is asked of its fixed containing block. With no containing
  block (#204) the body stands in. **An element with a `clip-path` between
  the box and its containing block stands in for the block** (Chrome 158,
  #2875's review): with one between the clipper and the box the clipper
  still clips, with one above the clipper the box escapes it, and a
  `clip-path` on the collecting root or inside it lifts nothing
  (`ComputedStyle::clip_path`, read for this alone: rinch paints no clip
  path). A `mask-image` needs no rule: its border-box clip is untagged and
  takes the fixed floor, so the lift never reaches below it (Chrome agrees:
  a mask between keeps the clipper, one above does not). Owned clips are
  pushed in tree-depth order and a mask takes the floor, so the run the
  lift takes is never interrupted by a clip it keeps; its `break` and a
  `continue` there are the same today. **Not lifted:** an absolute stacking
  context holding a fixed box that draws, on the software painter — its
  in-place lift raises the fixed floor to the top of the stack, which would
  keep the clips above the absolute's containing block on around that fixed
  box (`absolute_lift_would_trap_a_fixed_box`), so the absolute stays clipped
  as before. Hit testing carries the outermost clip a probe is outside of
  (`clipped: Option<u64>`, the clipping box) and an absolute entry clears it
  when `paint::absolute_escapes_clip` says that box is its containing block's
  descendant; a context holding such a box is entered under a clip
  (`holds_escaping_absolute`). Pins: `rinch-dom/tests/it/positioning/absolute_escape_2815_tests.rs`
  (pixels, both painting routes, Chrome 158) and
  `rinch/src/app/absolute_escape_hit_2815_tests.rs`.
- **No transform composition is needed.** A transform creates a stacking
  context, so `descend` never crosses one and every link lives in the collecting
  root's own untransformed space — the same space the entries' offsets are in.

Hit testing tests a link's **rect only**, ignoring its radii, matching the
`check_children` gate it stands in for; paint pushes the rounded shape. That is
the pre-existing rounded-corner divergence, not a new one.

**In-flow content is painted in phases** (#2276, `paint/phases.rs`). CSS 2.1 Appendix E paints a stacking context's in-flow, non-positioned descendants as passes, not box by box: every block background, border and box shadow (step 4), then every float, each whole (step 5), then every line's content — text, inline backgrounds, atomic inlines, outside list markers, replaced content, form values, outlines and scrollbars (step 7). rinch painted each in-flow child whole in tree order, so a later block pulled up by a negative margin, or one an earlier box's lines overflow into, hid that text, a float overhanging the next block went under its background, and an outside marker went under a later block. A float, an atomic inline and a flex or grid item restart the phases inside themselves (css-flexbox-1 §5.4: items paint as inline blocks), so a later flex item still covers an earlier one's text (Chrome 158). **The walk.** The phase is thread-local (`phases::request` before a child, taken by `paint_node` on entry, so every other caller enters whole); `paint_node_unmasked` draws its box visuals only in `Phase::All`/`Backgrounds` and its content only in `All`/`Content`, and pushes its clip in every pass, so an `overflow: hidden` box between the run and a line clips it in the content pass too. `paint_children_with_stacking` walks a split run three times: the plain branch over its box children, the stacking branch over its sequence's `InFlow` entries (all of them per pass, at the first one met). **Only where it matters.** `phases::splits` answers whether a child of the run reaches into an earlier child's extent (its box, its lines with their `text-shadow` and stroke (#3976), and its run's extents on an axis it does not clip — hit testing's flow extent plus the lines), with a positive-area test against the union of the earlier ones; blocks stacked one under the next share an edge and do not split, so the common document walks once as before. Extents and answers are memoised on each node (`Node::phase_extent`, `Node::phase_split`), stamped with the tree's `layout_epoch`, so a look-up is a compare and a hover, a pointer move, a scroll or a paint-only restyle recomputes nothing. A changed `text-shadow` or stroke is the exception: it clears the memo of the text's box and its ancestors (`phases::forget_extents`). Paint asks the question of the members it is about to draw — the children the cull keeps, gathered on a thread-local stack (`phases::Members`) — since two members outside the damage cannot change a pixel inside it. That holds only for ink the extent counts: a line's shadow left out of it was drawn under a later block in a partial frame and over it in a whole one, whenever a member outside the damage was what split the run (#3976). `box-shadow`, outlines and glyph overhang are still left out; a partial repaint beside 200 paragraphs measures two of them, and the answer is memoised when paint saw the whole run. Hit testing asks the memo (`run_paints_in_phases`), worked out over the whole run the first time after a layout, and its per-child loop is the plain one: the phased probe runs at the switch to the unlifted pass (a stacking context: at the last `InFlow` entry's index). (The first version memoised in `HitCache`, whose generation moves on every restyle and DOM write, and checked the probe per child: Perf CI measured +8% on a hover frame, +4.5–6% on pointer moves and +5% on a relayout, on pages with no overlap at all; after this round all four are within 0.5% of the base or below it.) Hoisting is not geometry: a child that becomes or stops being a stacking context without a layout (`opacity`, `transform`) is seen at the next layout; until then the run keeps the order its last layout decided. A run with floats beside later blocks splits (a block box overlaps the float beside it, and its background goes under the float). A false `true` costs two extra walks of the run and changes no pixel. Not modelled: ink outside the boxes and lines (a later box's shadow over earlier text, glyph overhang past a tight line box) does not make a run split, and a block-level replaced element's background is drawn with its content in the content pass. And an IFC root's own lines are still drawn before the floats among its children, where Chrome draws them after (lines wrap around floats, so the two rarely overlap). **Hit testing agrees** (`hit_testing::phased_run_hit`): in a split run, after any lifted boxes, the children's lines (the glyph cluster under the point, `visible_text_at`, also on a line overflowing its box), atomic inlines and flex items are probed first in reverse, then the floats, and only then the ordinary walk, which is the backgrounds pass — Chrome 158's `elementFromPoint` over earlier text under a later block's background answers the text's block, beside the text's end the later block. Hit testing's `flow_extent` holds an unclipped IFC root's lines for it, so the prune does not skip a subtree whose overflowing line the phased probe would hit, and `hit_test_prune_tests`' oracle runs the same passes (`phased_run_hit_with`) through its own walk. **Overflowing lines are hit everywhere** (#2956): `hit_test_node`'s final test also accepts an IFC root when `visible_text_at` finds a glyph cluster under a point outside its box (a line past a fixed `height`, or a `nowrap` line past its width), as Chrome 158 does, except where the root clips: per axis, as paint clips (`check_children`, the region its clip lets through), so an `overflow-x: clip` root's line below it is hit and one past its right edge is not, and `overflow: hidden`/`scroll` (both axes) hit none of their overflow. `event_target_at` then delivers the press to the element whose text it is. The prune reaches it through the same widened `flow_extent`, on each axis the root does not clip: down from the content origin by the layout's height (a line no taller than its box still overflows it when the padding or border pushes it out, so a size-only test would prune it), and across by the lines' own reach, `InlineLayout::lines_x_reach` (every line's line box and its placed content, measured when the lines are built), since a line can start left of the content origin — a negative `text-indent`, an rtl line wider than its box — where `0..width()` would prune it. `hit_test_prune_tests`' generator sets `text-indent`, `direction: rtl` and `nowrap` (from a copy of its stream, so the documents it made before are unchanged; perturbing the stream itself exposes an unrelated divergence, #3012). The lines are bounded where they are *drawn* (#3056): grown by `InlineLayout::relative_reach`, the sum of each direction's `position: relative` inline offsets (the bound `inline_box_reach` uses too), since `visible_text_at` hits moved text where it is drawn (`unmoved_point`). A relative span with its own sequence entry is hit there, but a split one (a block inside it, so no `ifc_root` and no entry) has its text only in an anonymous block's lines, reached only through this extent; before, the prune skipped it (seed 8 of `random_documents_hit_identically`, once #3004's text-layout changes put its text there). Pins: `rinch-dom/tests/it/paint_and_effects/paint_phases_2276_tests.rs` (Chrome 158 ink per case, plain and stacking-context host), `rinch/src/app/paint_phases_hit_2276_tests.rs`, `rinch/src/app/overflow_line_hit_2956_tests.rs` (#2956), `rinch/src/app/relative_line_extent_3056_tests.rs` (#3056).

**An inline element that is a layer is an entry that paints and is hit**
(#2819): positioned (`relative` or `sticky`), or a stacking context. It has no
box, but `paint_sequence_entry` draws its runs at its place in the
sequence (`paint_layered_span`, its IFC root's paint leaving them out), and
hit testing tries the same entry: the atomic inlines it holds
(`text_query::layered_span_boxes`), or the whole sequence of one that is a
stacking context, its absolute boxes with it (#3956), then its moved text and
padding (`text_query::own_content_at`), which answers the IFC root, under the
entry's clip chain. Detail: `positioning.md`, "A relative inline element
paints as a positioned box". An **atomic** inline (an image, an
`inline-block`) that is positioned or a stacking context is a box, painted and
hit from its entry as a block-level one is (#3956,
`text::atomic_paints_in_own_entry`); any other is drawn by its line. An entry
sorts at `Node::stack_level`: a `z-index` counts on a positioned box and on a
flex or grid item, not on a box that is a stacking context for its `opacity` or
`transform` alone.

**A stacking context's own lines go right over its negative layer** (#3982).
`PaintOrder::below_content` counts the entries with a negative `z-index`, which
come first; what the root draws itself on its lines (an IFC root's text, inline
backgrounds and atomic inlines, or the lines of an inline element that is a
layer) is drawn after those and before the rest, as in Chrome 159. It used to
be drawn before the whole sequence, so a `z-index: -1` box covered the text of
its context. Three readers take the place from that one count:
- **Paint:** `paint_children_with_stacking` takes the node's own content as a
  callback (`OwnContent`) and calls it there; a node that is no stacking
  context, or has no children, draws it first. `grouped_by_clip` keeps the
  negative entries first, since the lines are drawn under no entry's chain.
- **Hit testing:** `own_lines_hit`, tried in `probe_sequence` between the two.
  A point the lines take answers the root; anywhere else the negative box is
  hit, and the root's own box after it. A negative entry inside a
  relative split inline is not lifted over its siblings with the others.
- **The raw input map:** `surface_map`'s `own_lines`.

What takes a point on the lines is one rule, `text_query::own_content_at`, for
a stacking root's own lines and for an inline element's own entry; the raw
input map lists the same rects (`own_content_rects`). It asks per inline
element, as Chrome 159 does: a glyph is its element's between its font's ascent
and descent, not in a tall line's leading; an inline element around it takes it
over its own font's rows when the glyph's element does not (`pointer-events`,
`visibility`), and the padding of one inside it that takes nothing; padding and
borders are their element's; the spaces a line drops at its end are nobody's;
what an inline element draws in its own entry is asked
there, though the inline elements around it still hold its place on the line
(so `visible_text_at`, which finds a hidden root's text and overflowing lines,
leaves that text out).
`user-select` has no say. The ordinary in-bounds test cannot be used here: it
answers the root wherever the point is in its box, and that box is under the
negative layer.

**The selection wash goes with the text it is under** (`paint/content_highlights.rs`).
An IFC root draws the wash (the read-only selection, and the editor's held
boxes, #2666) between its backgrounds and its text. An inline element in the
negative layer (`LayeredSpans::is_under_root_lines`) has its text drawn before
that, so it draws the wash over its own bytes, under its text, and the root
leaves them out. One drawn over the root's lines draws the wash again over its
background. A sequence with a negative layer therefore holds its highlight
boxes before it paints any entry (`hold_highlights_up_front`).

**Hit testing prunes and caches** (update-path audit F2.1). A pointer move used
to run two full hit tests, each O(document): every stacking root rebuilt its
`PaintOrder`, and a non-clipping box probed all its children because they may
overflow it, so every off-screen row of a scroller was visited. Now one hit test
per move is shared by `data-onmousemove`, the drop-target search and hover, and
one per press by everything a press asks (#908: the `data-onmousedown`
dispatch, the editor, the focus claim, the draggable search and each phase of
the click — nine for a toolbar press over a focused editor). Both go through
`RinchApp::shared_hit` (`move_hit` is it against the app's own document), which
remembers the last answer with the hit cache's generation and the point, and
re-tests once the generation has moved — a handler that mutated the document in
between. The memo is dropped at the top of every `handle_event`, because a
transition or animation tick moves a `transform` without moving the generation
(see below). The `data-onmousemove` walk is skipped outright while
`ElementCounts::mousemove_handlers` is 0. The walk skips a child whose **flow
extent** misses the point — the union of every box `hit_test_node` can test when
it enters that child as an ordinary node (its own box, plus its non-hoisted
children's extents unless it clips). In-flow and positioned `z-index: auto`
entries are pruned on it, and so is a stacking context whose flow walk passes
over no box painted at a stacking root (#1719: its sequence is then exactly its
flow walk; that bit is a separate memo, `HitCache::hoists`, computed only for a
stacking context the hit test asks about, and a box that clips answers it
conservatively, "hoists", without walking). A stacking context
that hoists something is always entered, since its hoisted descendants can be
anywhere; one with nothing in its box tree builds no sequence. Pin:
`prune_tests::stacking_context_rows_hit_identically` (against the unpruned
walk). Extents and hit-test stacking sequences live in
`NodeTree::hit_cache` (`rinch_dom::hit_cache`), valid until its generation
moves: every mutating `DomDocument` method that changes something (an identical
attribute or text write returns first), `resolve_styles`, `resolve_layout`
(except on its paint-only path, which moves no box — #911),
`NodeTree::push_dirty` and `remove_subtree` bump it, and so does a transition
or animation tick — **only** for a node whose `HitStyleKey` it changed (the
`computed_style` inputs the cache depends on: `display`, `position`,
`overflow`, `opacity < 1`, `visibility`, whether `transform` is `none` (#415),
`z-index`, `pointer-events`, left/top padding and border). `AboutToWait` ticks
after every batch, so an unconditional tick invalidation made every real move
cold, and a colour animation (a `Loader`) must not either. The transform
**value** is deliberately not keyed — a transformed box is a stacking context,
so no flow extent or cached sequence offset holds it, and `descend` reads it
live — which keeps a `Drawer`/`Popover` slide warm. `filter` and `mask-image`
make a stacking context too and are not keyed: no tick writes them (#3982; the
type's doc says what animating one would need). Only opacity, transform,
visibility, padding and border widths are animatable, so only those key fields have tick
fixtures (`prune_tests::a_*_tick_*`, each killing the mutant that drops its
field). **A write straight into `tree.nodes[..]` that changes
`layout`, `scroll_offset` or `computed_style` without going through one of
those must call `tree.hit_cache.invalidate()`**, or the next hit test answers
from the old geometry. `app::hit_testing::prune_tests` is the oracle: the walk
as it was before, verbatim, compared point by point with the pruned one over 60
generated documents (positioned, fixed, transformed, clipped and scrolled
boxes, `z-index`, `pointer-events: none`, `display: contents`) before and after
a scroll, a restyle and a removal. Measured: a warm move over a 500-row
scroller went from 2 hit tests visiting 1986 nodes to 1 visiting 4, including
with `AboutToWait` between moves (`a_move_after_about_to_wait_is_warm`,
`a_colour_animation_keeps_moves_warm`).

**`visibility: hidden` is per node, not per subtree** (#843). A hidden box is
not hit itself and offers no scrollbar (paint draws neither, #829), but
`visibility` is inherited and a descendant may set it back to `visible`; paint
draws that descendant and Chrome's `elementFromPoint` answers it, so
`hit_test_node` (and so the scrollbar search, which is that walk) walks below a hidden node. They
skip its whole subtree, as they always did, when nothing below it is visible:
`shows_below`, a third memo (`HitCache::shows`), answered over the box-tree
children (an anonymous block has no DOM children; its wrapped inline content is
what it shows) and asked only of a hidden node, so a visible tree pays one enum
test per node and an all-hidden one (a closed `Drawer`) one walk per
generation. **Paint and the stacking collector skip the same subtrees** (#2137):
the memo and `hides_own` live in `rinch_dom::visibility`, and
`visibility::subtree_shows_nothing` is what `paint_node`, its one-level-up cull
`paints_nothing_within` and `Collector::collect_hoisted` ask. Every visual paint
emits is gated on the visibility of the element it belongs to, so a subtree
with no visible element draws nothing; before #2137 paint entered every node of
a closed overlay, ran its IFCs through the text mask, and the collector hoisted
its positioned boxes into the enclosing sequence, where each translucent one
pushed an empty group layer. The memo is right for paint for the same reason it
is for hit testing — the hit cache's generation moves on every change of
`visibility` (`resolve_styles`, a tick's `HitStyleKey`, which holds it,
`propagate_inherited_visibility`) and of the box tree — and a tick is the case
that matters: `resolve_layout` after it takes the paint-only path, which moves
nothing, so a tick that reveals a descendant of a still-hidden node must
invalidate itself (`hidden_subtree_cull_2137_tests::a_tick_that_reveals_a_descendant_reaches_paint`
kills the mutants that drop it). Two exceptions keep the walk: under an open
scroll container that draws bars, the collector keeps a hidden entry, since it
can be the container's last contained entry and the bars are drawn after that
(#1717; paint still skips the entry on arrival); and while a paint-order watch
is on (#1865 S4), paint and the collector both walk, so a watched hidden node,
in flow or hoisted, is started where it was. **An anonymous block box is judged
by its container's visibility, read live**, and a text child counts by its
parent element's, the rule the text mask draws it by: the box copies its
container's `visibility` once, when layout builds it
(`ComputedStyle::for_anonymous_box`), and opening a box built closed changes
only `visibility`, which is paint-only, so the copy stays `hidden`. Read from
the copy, a `Drawer` built closed opened without the bare text of its rows
(review of #2137); hit testing skipped that text the same way, which predates
#2137 and is fixed with it. Either rule alone closes it; the pins
(`bare_text_of_a_panel_built_closed_shows_when_it_opens`,
`random_documents_changed_after_layout_paint_the_same`, which mutates random
documents after their first layout) fail with both removed.
`rinch_dom::visibility::set_hidden_subtree_cull(false)` turns the skip off, for
the differential tests that compare the two pictures byte for byte. A text node takes its parent's visibility. An IFC's text is hit as
its root, so a hidden IFC root still answers a point over the glyphs of a
visible inline element in it (`visible_text_at`: the cluster under the point,
its `IfcTextRange`, that text node's parent element); Chrome answers the span
itself, which desktop never does for inline text, visible root or not.
**A press on an inline element's padding or border reaches the element**
(#2618). An IFC's text is hit as its root and refined to the text under the
glyph (`hit_testing::text_node_at`, which `event_target_at`, the click,
drag, focus and `user-select: all` paths start from); the edge boxes that
hold an element's padding and border on a line (#1426) name no node, so a
point there, or in the vertical padding above and below the glyphs, reached
the block. Where no glyph is under the point, `text_node_at` now asks
`rinch_dom::paint::inline_element_at`: the fragments' border boxes exactly as
`inline_background_rects` draws them (one function, `span_fragment_rects`,
computes both; paint snaps them to device pixels, the hit test reads them
unsnapped in CSS px), for every element with a background, a border or a
padding (a padding alone draws nothing but is hit, as in Chrome), hidden ones
left out, the last in document order winning (a nested element before the
one around it). It answers the element, not a text node. Its margin is not
hit. The follow-ups (#2647, pinned by
`rinch/src/app/inline_box_hit_2647_tests.rs`, 6648 points against Chrome
157): **an element that takes no pointer events** (`pointer-events: none`,
or not visible) passes a point in its padding to the last element around it
whose own box holds the point, else the block, not to its parent wherever
the point is: `event_target_at` asks `inline_element_at_where` with
`takes_pointer` off the glyphs (over a glyph it still walks up from the
text's element). **An element holding only an atomic inline** (a link around
an image) is gathered from the in-flow atomic inline boxes of the layout
(`Layout::inline_boxes`) as well as from the text ranges: it holds no text,
so a padding-only one (no background or border to be recorded) was never
asked. **Padding past the block's box:** a line near the block's edge lets a
padded element reach out of it, and Chrome hits the element there. An IFC
root's `flow_extent` grows by `paint::inline_box_reach` (every line's content
area and line box grown by the largest inline padding and border above and
below, as wide as the line's reach, moved by any relative inline element;
`None` without an inline element that has a box, so a paragraph of bare text
keeps its extent), and `hit_test_node` takes a point outside the root's box
when `inline_box_at` finds an inline element there that takes pointer
events (not for a root that clips, or a hidden one). The press asks
`event_target_at` once: `RinchApp::shared_event_target` memoises it with the
hit (`HitMemo::target`), and the click-focus, click-claim and draggable walks
read it (each asked again before, up to three times a press). Nothing is cached: it reads the lines and live styles at
the press, so the hit cache's generation needs nothing new. Pin:
`rinch/src/app/inline_box_hit_2618_tests.rs`, 275 points against Chrome
157's `elementFromPoint` (scene in `rinch-dom`'s
`tests/support/inline_geom_2616.rs`).

**Hover, the cursor and the mouse events target the inline element too**
(#2648). `RinchApp::shared_target` is `shared_hit` refined by
`hit_testing::element_of_target` of `shared_event_target` (`event_target_at`'s
answer memoised with the hit in `HitMemo::target`, a text node taken to its
parent element).
`:hover` (`update_hover`), `:active` and the focus a press takes
(`claim_press_focus`, and `handle_click`'s check that the press keeps the
claim, so the two still agree), the cursor, `onmouseenter`/`onmouseleave`,
the `data-onmouse*` handlers, `oncontextmenu`, `onwheel` (and a pinch) and
the `title` tooltip start there, as Chrome 157 sends them. What asks about
the block's text keeps the hit: text selection, the editor's caret, link and
image hover, render surfaces, scrolling, drop targets. **The cursor:** the
target's `cursor`; the I-beam over selectable text only when that is
`auto`, so a link's `cursor: pointer` shows over its text (before, any
selectable text forced the I-beam, whatever the element said). **Enter and
leave** are the DOM's `mouseenter`/`mouseleave`
(`RinchApp::dispatch_enter_leave`): every element of the old hover chain not
in the new one leaves, innermost first, then every new one enters, outermost
first (Chrome's order); the chain is kept on the app (`hover_chain`), not
walked from the tree's hovered node, which a removal clears. All of this is
`RinchApp::hover_at`, which `AboutToWait` also runs at the last pointer
position after a frame that moved the geometry under a still mouse (#2766,
`docs/internals/pointer-drag-tooltips.md`). Before, a change
of hovered node fired `data-onleave` on the nearest ancestor of the old node
carrying one and `data-onenter` on the new one's, so a move between two
children of a `data-onenter` element left and re-entered it. **Cost:** the
hover path asks `inline_element_at` on every move off a glyph, so it prunes
(#2647): only elements with a box are gathered, without hashing (an
element's text is one run of the ranges, so only those met on the previous
range's walk can be extended), and, when no element is moved off its line by
`vertical-align` or `position: relative`, only the lines whose content area
grown by the largest padding and border reaches the point are read
(`FragmentLines::of_lines`) and only the elements on them are measured. A
paragraph of 1000 padded links: 1.35 ms → 63 µs per call off a glyph
(release), 1000 bare links 76 → 15 µs. Bench: `rinch-bench`'s
`pointer_move_inline`. Pin: `rinch/src/app/tests/inline_hover_2648_tests.rs`
(105 moves and 7 presses against Chrome 157, driven by real mouse input).
Not matched: in an inline element's padding with `cursor: auto` Chrome shows
the arrow (no text is under the pointer), rinch the I-beam.

Before #843 the walks returned `None` at the first hidden node, with a comment
fearing Stylo would leave a child's inherited `visible` stale when an ancestor's
class changed; `hidden_ancestor_hit_843_tests::toggling_an_ancestors_visibility_reaches_the_inheriting_child`
measures that it does not (class and `style` toggles both reach the child).
The prune oracle walks hidden subtrees unconditionally.

**A scroll is the one partial invalidation** (#911). Every scroll-offset write
in the shell — the wheel (touch scrolls arrive as wheel events), a scrollbar
drag, `apply_scroll_into_view` (every `scroll_into_view` and
`scroll_to_fraction`), `set_scroll_top`/`set_scroll_left` — goes through
`NodeTree::mark_scrolled`, which calls `HitCache::invalidate_scroll`: the
generation still moves (so `move_hit` re-tests) and every stacking sequence is
dropped, but extents are kept. An extent is relative to its own node and reads
only its **own** scroll offset, never an ancestor's, and a box that clips — every
scroll container but an inline span — does not fold its children in at all, so scrolling one
changes no extent anywhere. A box that does not clip and has a scroll offset
anyway (`set_scroll_top` can give one that, and so can the wheel, which finds a
non-atomic inline `overflow: auto` span as a scroll container) drops every
extent, as a full invalidation does: keeping the rest would mean recording each
extent's parent as it is computed, and that bookkeeping cost the first pointer
move after every layout 5% of its instructions (`shell::pointer_move_cold`,
measured after #962 merged with it). A new
input to `flow_extent` that is not relative to its node breaks this. (Layout's
own clamp and the `display: none` reset are inside passes that invalidate in
full.) A new scroll-offset writer that changes nothing else should use
`mark_scrolled`, not `push_dirty`, or every notch rebuilds every row's extent.
The wheel arm runs **one** hit test for both the render-surface check and the
scroll routing. Measured on 500 rows: the second and later notches went from 2
hit tests and 493 extents to 1 and 0
(`perf_regression_tests::scroll::a_second_wheel_notch_recomputes_no_extent`); the first
notch after a layout still finds the cache cold (498).
`prune_tests::nested_scrollers_scrolled_one_at_a_time_hit_identically` and
`a_resize_that_moves_percentage_boxes_drops_the_memo` are its oracles.

**A scroll offset is kept on the device pixel grid** (#1543). `mark_scrolled`
floors the offset just written to a multiple of `1 / NodeTree::device_scale`
(`NodeTree::snap_scroll_offset`; the scale is set beside the Stylo device pixel
ratio, `RinchApp::set_device_pixel_ratio`), before anything reads it, and
layout's clamp writes the floored range end. So every reader — paint on both
backends, hit testing, damage, `out_of_flow::replace_after_scroll`,
`scroll_top()` — sees one offset, and scrolled content moves rigidly by whole
device pixels, as in Chrome. Before, the software painter's per-glyph
nearest-pixel placement (`skia_painter.rs`'s `CachedGlyph`) rounded each glyph
and each baseline on its own at every fractional device position (125%/150%,
or a fractional wheel delta at 100%), so text re-spaced while it scrolled. The
wheel keeps what a delta leaves below the grid (`Node::scroll_remainder`), or a
slow touchpad's sub-pixel deltas would floor back to where they started; every
other writer zeroes it (`mark_scrolled`, the clamp, the `display: none` reset); a
reveal that scrolls **down** (`apply_scroll_into_view`) rounds up instead,
within the range, so the box is not left a fraction under the edge. The cost:
`scroll_top()` answers the snapped value (a `set_scroll_top(10.33)` at 125%
reads back 9.6), the last fraction of a device pixel of a range that is not on
the grid is unreachable, and a display-scale change re-snaps every offset
(`NodeTree::resnap_scroll_offsets`, from `RinchApp::set_device_pixel_ratio`). Pins:
`rinch-dom/tests/it/scroll_and_transforms/scroll_device_snap_1543_tests.rs` (rigid shift, pixel by
pixel, at 100/125/150%), `app/tests/scroll_device_snap_1543_tests.rs`.

**A scroll offset stays inside its range** (#3928, #1368), on both axes and at
both ends (an rtl container's x range is `-range..=0`), for every scroll
container, `overflow: hidden` included. `rinch_dom::scroll_range` holds the
rules; its module docs are the reference. In short:

- `set_scroll_top` and its siblings write through
  `NodeTree::write_scroll_offset`. With the layout current
  (`NodeTree::layout_is_current`) the value is clamped there and then. With a
  layout owed the present range is the wrong one (a batch that appends a row
  and scrolls to it would stop at the old end), so the value is stored as
  written, which is what `scroll_top()` reads meanwhile, and listed in
  `ScrollState::unsettled`.
- The range comes from the box's kept extents (#3934, `paint-and-damage.md`
  "A container's whole extents are kept too"), so a write measures the content
  only if it is the first to ask since something changed; with a layout owed it
  measures nothing.
- Every `resolve_layout` ends by settling that list, **on the paths that run no
  Taffy compute too**. That is what #3928 was: only the compute clamped, and
  the text cut-off (#3313) skips the compute for a text whose box measures the
  same, so a log whose lines changed every tick never clamped a write past its
  end, and painted empty.
- `scroll_height()` read with a layout owed is the old height, where a browser
  would have laid out. `ScrollState::stale_extents` remembers what was
  answered, and a write of that value (or of it less the client size) in the
  same batch means the end and settles at the new one. An infinite value
  always means the end (`NodeHandle::scroll_to_bottom` writes one). The cost: in a
  batch that has changed something, an offset the app clamped itself to
  `scroll_height() - client_height()` is that old end too, and lands at the new
  one, where a browser would have clamped to the new height. So is a saved
  `scroll_top()` of a box that was at its end, written back to hold it there
  in a batch that also reads `scroll_height()`; leaving the offset alone holds
  it.
- One `onscroll` per real move: a settled write compares with the offset from
  before the batch's first write, after the re-snap, so a write that ends where
  the box was is silent. `queue_scroll_clamp` queues nothing for a box still in
  the list.
- `clamp_scroll_offsets` clamps every other scrolled container after a layout,
  a text-only pass and a cut-off text write. It leaves the listed ones to the
  settling: one `resolve_layout` can lay out twice (list markers), and a write
  to the end clamped by the first would have lost its aim.
  Each clamp is marked as a scroll, after a compute too: a compute
  damages only the boxes whose own rects changed, and the clamp moves
  everything else in the scroller on screen.
- A smooth write is aimed the same way, and the animator starts it after
  the owed layout (`start_smooth_scroll_requests`, from `after_layout`), in the
  same frame, so an animation that dirties layout every turn cannot starve it.
- "Is this a scroll container?" has one answer: `Node::is_scroll_container`
  (`overflow` `hidden`, `scroll` or `auto`, on a box it applies to, so not on a
  non-atomic inline or a `display: contents` element); `scrolls_x`/`scrolls_y`
  are the same less `hidden`. Read no raw `overflow` for it.
- A rendered element that is no scroll container is at 0 after its layout and
  takes no write. Where it was is put by (`ScrollState::put_by`) and given back,
  held to its range and with no `onscroll`, when it scrolls again, as Chrome
  159 does: before that a scrolled block made `display: inline` painted its
  content shifted for good. A detached or hidden element keeps an offset
  written to it, for the box it will have; one shown again after `display:
  none` starts at 0, where Chrome gives the old offset back.
- A paint-only change that shrinks a range (a `transform` on a
  descendant) clamps nothing until the next layout or write.

Pins: `rinch-dom/tests/it/scroll_and_transforms/scroll_range_3928_tests.rs`,
`app/tests/scroll_range_3928_tests.rs`.

**Two behaviour changes that follow from the rules, are CSS-correct, and will
still surprise someone.**

- **An `absolute` with no positioned ancestor now escapes an intervening
  *static* `overflow: hidden` entirely.** It resolves against the initial
  containing block (#204), so no `overflow` box between it and the root is in
  its containing-block chain and its chain is empty. Before, that box was a
  stacking context and its bracket caught everything hoisted into its sequence,
  so the absolute was clipped. **Measured against Chromium**, not reasoned:
  `elementFromPoint` 100px outside a static `overflow: hidden` 200x200 box
  answers the absolute, and its `offsetParent` is `BODY`. On a transparent
  borderless window the visible form is an absolute painting into the rounded
  corners; the remedy is the browser's — put `position: relative` on the wrapper
  you meant to clip with.
- **A `z-index: -1` descendant of a scroller now sorts into the *body's* step 1**
  rather than the scroller's, so it paints behind the scroller's own background
  instead of merely behind its content. Still clipped by the chain. This one
  follows from the same rule rather than being separately measured — the
  scroller is not a stacking context, so it cannot hold a negative-`z` layer of
  its own.

**Cost.** `TinySkiaPainter::push_clip` fills and intersects a mask over the
clip's bounds (it allocated a full-surface `Mask` per push until the painter
pooled them — see **The software painter's caches** above), so a
push is not free — but consecutive entries that share a `ClipSpan` share one
push, which is exact rather than a heuristic (identical spans name identical
clips), and it collapses the shape that motivated the worry: a scroller with 200
positioned rows is **one** push, not 200. Measured at 1200x800, software
painter, best of 40: 200 positioned rows in one scroller 1.82 → 1.90ms (+4.5%);
an adversarial 50 scrollers x 4 rows — one push per scroller, so **50**, since
each scroller's own entry carries no chain and interrupts the run — 2.73 →
3.08ms (+13%). Building the body's sequence went 1 → 3us.

`clip_chain_tests::consecutive_entries_that_share_a_chain_share_one_clip_push`
is the pin, and **the 50-scroller assertion is the load-bearing half of it**.
The headline "200 rows = 1 push" is a *fixed point*: one scroller means the clip
table only ever holds one chain, so a collector that reused far less still
answers 1. Reusing the table's head instead of its tail leaves every pixel and
every tap identical — pushing the same geometry twice is idempotent — and takes
the 50-scroller case to **197** pushes and a 197-entry table. Do not simplify
that fixture down to one scroller: the reuse would then have no test at all, and
a refactor could quietly 4x the mask cost in the exact workload benchmarked
above. The
containment skip the scoping proposed (don't push a clip the entry is entirely
inside) is **not** implemented: a sound version needs a subtree extent per entry,
which is a new per-frame walk for every positioned box, and the run reuse already
took the realistic case.

**A highlight box is painted with the content it highlights, not at its place in the sequence** (#2666). A node given an owner by `DomContent::set_highlight_owner` (the editor's selection wash) is held when `paint_sequence_entry` reaches it — with the offsets and transform it would have been drawn with — and `paint_node_unmasked` draws it from the owner's paint: after the owner's background, border, outline and (an IFC root) inline backgrounds, before its text and in-flow children, under whatever clips are open for the owner. That is Chrome's order for a selection (backgrounds, then the selection, then the glyphs), which CSS stacking cannot express for a separate box: a `z-index: -1` layer paints before every in-flow background of its stacking context, a `z-index: 0` one after every glyph. A held entry no owner took (an owner culled by the damage, or met before the highlight) is painted when its sequence ends; one owned by a collapsed block (#2624) or `position: fixed` is not held. The read-only `user-select: text` highlight moved to the same point (it was painted before the inline backgrounds, so an opaque `code` or `mark` covered it). Hit testing and damage are unchanged: the box keeps its own layout, transform and `previous_painted_rect`, and its pixels stay inside it.

**A `position: fixed` box is hoisted to its NEAREST ancestor stacking context**,
not to the body (#545). It is viewport-*positioned*, not viewport-*stacked*: its
entry keeps zeroed offsets, an empty clip chain and the body's transform, but it
is entered in the sequence CSS says owns it. (A fixed box whose containing
block is a transformed ancestor is not viewport-positioned at all, #1372:
`Node::box_position` reads `absolute` for it, so its entry takes the
accumulated offsets, the root's transform and bracket, and a chain truncated at
that ancestor — `positioning.md`.) Its empty clip chain is not what makes it
escape the clips above that context — paint's lift is (#549, the clip-chain
rules above). It used to be pulled out to the body
whatever lay between, which compared two `z-index` values across two stacking
contexts — the same fault `overflow` caused before stage B. A `z-index: 99`
dismiss backdrop escaped a wrapper its `z-index: 100` panel could not and covered
it; and under a wrapper whose own `z` was *above* 99 (`Modal` and `Drawer` at 201,
`Notification` at 300) the backdrop sank beneath the whole wrapper, so a popup
inside a modal could not be dismissed at all. Chromium does neither. There is no
`is_body` flag in `stacking.rs` any more: the body is simply the outermost
stacking context.

**Containment** (#1372): CSS makes a *transformed* ancestor the containing block
of a fixed descendant (and an `opacity` one not). rinch models it since #1372 by
treating such a box as an absolute one resolved against that ancestor
(`OutOfFlowKind::AncestorAbsolute`, the #386 machinery): placed, clipped,
painted under the ancestor's transform and hit there, in paint and hit testing
alike. Before it, every fixed box was placed against the viewport and handed the
body's transform — wrong, but consistently.

**Stage C reverted both workarounds.** `.rinch-dropdown-menu__backdrop`,
`.rinch-select__backdrop` and `.rinch-app-menu-bar__overlay` are `position:
fixed` again, and `build_overlay`'s compensating offset is gone with them. That
buys back two behaviours, each pinned by a pair of tests in
`popup_backdrop_hit_tests` — one asserting the behaviour, one asserting the
`absolute` spelling did not have it: a tap **outside the popup's clipping
ancestor** dismisses, and a tap on the **app's own fixed chrome** dismisses
rather than being taken by the chrome.

The overlay's `position` and its offset had to move **together**, and the test
that says so fails from *both* sides: flipping only the `position` fails
`the_below_titlebar_overlay_covers_the_whole_window` at the window's bottom edge,
flipping only the offset fails the same test at the title bar. Stage C also
needed **#545** as much as stage B — the reverted overlay lands in
`.rinch-app-menu-bar__inline-layer`'s own sequence at 199 beside the row's 201,
measured, so the "199 and 201 in one sequence" its comments describe is literally
what happens. Hoisted to the body it would have sat at 199 against the *layer's*
200, which orders the same way: every test would have stayed green with the
comments' mechanism wrong.

**Key files:**
- `crates/rinch-dom/src/stacking/` — the paint sequence and the clip chain
- `crates/rinch-dom/src/paint/clip.rs` — the clip predicate and shape
- `crates/rinch-dom/src/paint/painter.rs` — Abstract `Painter` trait
- `crates/rinch-dom/src/paint/vello_painter/` — GPU backend
- `crates/rinch-dom/src/paint/skia_painter/` — Software backend
- `crates/rinch-dom/src/paint/document.rs` — `paint_document()`; `paint/mod.rs` — `paint_node`
- `crates/rinch-dom/src/paint/dirty_region.rs`, `damage_walk.rs`, `damage_reach.rs` — dirty region computation
- `crates/rinch-dom/src/paint/paint_cull.rs`, `zero_box.rs` — subtree pruning
- `crates/rinch/src/app/scene_build.rs` — `build_scene()` (GPU); `app/software_frame.rs` — `build_pixels()` (software)

## What a frame asks Vello for

Vello allocates tiles over a clip's or a layer's whole bounds, whatever they hold,
so a window-sized clip or layer around nothing still costs a window of tiles
(#2069). Five rules keep that out of the scene:

- `Collector::collect_hoisted` does not enter a `display: none` subtree, nor a
  `visibility: hidden` one with nothing visible in it (#2137; a closed overlay),
  except under an open scroll container whose bars it orders. On Vello that
  also changes clip edges in one case: a hidden entry used to split two runs of
  entries under the same clip into two clip layers (its own chain was switched
  to, then back), and without it the runs share one, which antialiases at that
  clip's edge as gathered entries do (below): measured on lavapipe, 194 pixels
  of a 30px-radius edge move by up to 23 levels. The picture is the one the
  page without the hidden box paints, and the software painter's does not move
  (`gpu_a_hidden_entry_between_two_runs_of_one_clip` and its rinch-dom twin).
- `opacity_layer_shape` gives a subtree proved to paint nothing an empty rect.
  `opacity_layer_bounds`, which damage reads, keeps answering `UNBOUNDED` there.
- `paint_sequence_entry` skips an entry that paints nothing before it switches
  clip chains, and asks only when the switch would close an open clip.
- `VelloPainter::push_clip` leaves out a clip that holds the whole region, judged
  only while every open clip is an axis-aligned rect. On the split path the clip
  is still recorded and mirrored into slices.
- `PaintOrder::grouped_by_clip` gathers entries under one chain across entries
  whose chains share no device pixel (#1645), below.

The first two callers to **trust** `Extent::Nothing` are `opacity_layer_shape` and
`paints_nothing_at_all`, so the walk must see everything paint draws. A box
collapsed to no area still draws its own inline content, which overflows it:
`Walk::inline_extent` is read by both arms of `Walk::node` for that reason.

### Entries gathered by clip chain

`z-index` can alternate two panes' rows, `[A], [B], [A], [B], …`, with no prefix
for `switch_clip_chain` to keep open, so each entry closed one pane-sized clip and
opened another. `paint_children_with_stacking` paints the permutation
`grouped_by_clip` returns instead. Hit testing keeps the true sequence: nothing it
reads changed.

**What is proved.** An entry is only moved past entries it is proved apart from.
It paints inside its chain's clips on the painter's own stack, so whatever it draws
stays inside them, shadows and a fixed descendant included (a lifted fixed entry
leaves only its own root's bracket, #549). So the *move* needs only the clip rects,
never an entry's ink. Two chains are apart when their intersected rects, under
`node_transform` and rounded out to whole device pixels, share no pixel. The
rounding matters: clips meeting inside a pixel both antialias it, so a seam at
100.5 keeps its order and a seam at 100 does not have to.

**What is not: merging changes pixels at clip edges on Vello.** Gathering also puts
entries of one chain into one clip layer, and on Vello a clip is an isolated layer
on every tile its edge crosses. An accepted cost (#2074). Measured on RADV 890M at
Msaa16, A1 z1, B z2, A2 z3 with pane B clear of A; tiny-skia was byte-identical in
all three:

| Case | Pixels | Up to | What changes |
|---|---|---|---|
| Rounded pane, two opaque rows | 194 | 61 levels | Ungrouped applies edge coverage once per clip layer, grouped once |
| A2 `filter: grayscale(1)` (`BlendMode::Saturation`) | 3072 | 48 levels | The 16px tile ring inside the clip edge goes |
| In-scene `GameViewport` clear (`clear_viewport_box`) | 3072 | 235 levels | Grouped clears the ring |

The result already depended on how entries interleave. It still does: an unrelated
pane moving can start or end a grouping, and those edge pixels change with it.
`gpu_clip_groups_1645_tests` pins the first two.

**A drag ghost is not grouped.** `paint_subtree` paints under `Affine::IDENTITY` and
its scene is appended at a fractional `translate`, so its device pixels are not the
ones `grouped_by_clip` would judge: panes meeting on a whole pixel could swap and
share a pixel. `SnapshotPaintScope` keeps the true sequence for it.

**The rule.** An entry joins the newest group of its chain only if every group
after it is apart from the chain. An empty chain can reach everywhere, so nothing
passes it. Chains are compared by content, since one chain can sit twice in
`PaintOrder::clips`.

**Bars.** Deferred scrollbars are drawn outside their scroller's clip, so no chain
says where they reach. Nothing crosses a `DeferredBars::after`, and the loop
matches `after` against the **position** painted, not the entry's index: a
gathered entry can fill a different place in its segment.

**Cost.** One pass over the entries when fewer than two changes of chain make
grouping impossible, with no allocation, and at most `CLIP_GROUP_LOOKBACK` chain
compares an entry otherwise. No subtree is walked.

**Ruled out.** Narrowing or eliding the clip to the entry's extent would need
`layer_bounds` to bound ink, which it does not: glyph ink past a line box is not
caught, and #550's absolutes are under-measured for its bounds callers. That loses
ink on both renderers, where grouping's changes are confined to clip edges on Vello.

**What it does not gather.** Chains that differ only in an inner link (`[A, r1]`,
`[B, s1]`, `[A, r2]`) are different chains, so each still reopens `A`. An entry
with no chain between two others is a wall, even if it draws nothing; the
`window_tiles_tests` finding stays at 3 clips rather than 2 for that reason.
