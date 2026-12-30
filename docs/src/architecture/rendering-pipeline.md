# Rendering Pipeline

Rinch uses a multi-stage rendering pipeline that transforms component code into pixels on the desktop backend. Two rendering backends are available: GPU (Vello/wgpu) and software (tiny-skia/softbuffer). The web backend uses browser-native DOM instead (see note at the end).

## Pipeline Stages (Desktop)

```
┌───────────────────────────────────────────────────────────────┐
│                   1. Component Input                            │
│  #[component] functions + rsx! macro generate DOM construction │
│  code via __scope.create_element(), create_text(),             │
│  create_effect()                                               │
└───────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌───────────────────────────────────────────────────────────────┐
│                   2. DOM Construction                           │
│  DomDocument creates nodes programmatically via RenderScope   │
│  (RinchDocument uses Taffy + Parley on desktop)               │
└───────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌───────────────────────────────────────────────────────────────┐
│                   3. Style Resolution                           │
│  Stylo (Firefox's CSS engine) computes styles for each node   │
└───────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌───────────────────────────────────────────────────────────────┐
│                   4. Layout                                     │
│  Taffy computes the position and size of each element         │
└───────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌───────────────────────────────────────────────────────────────┐
│                   5. Painting (via Painter trait)                │
│  paint_document() walks the DOM tree and emits drawing        │
│  commands through the abstract Painter interface               │
└───────────────────────────────────────────────────────────────┘
                              │
                    ┌─────────┴─────────┐
                    ▼                   ▼
┌──────────────────────────┐  ┌──────────────────────────┐
│  6a. GPU (Vello)         │  │  6b. Software (tiny-skia) │
│  Scene graph → wgpu →    │  │  Rasterize to RGBA pixmap │
│  GPU compositing         │  │  → softbuffer → display   │
└──────────────────────────┘  └──────────────────────────┘
                    │                   │
                    └─────────┬─────────┘
                              ▼
                          Display
```

## Input Stage

User code defines components using the `#[component]` macro and `rsx!` macro:

```rust
#[component]
fn counter() -> NodeHandle {
    let count = Signal::new(0);
    rsx! {
        div {
            p { "Count: " {|| count.get().to_string()} }
            button { onclick: move || count.update(|n| *n += 1), "+" }
        }
    }
}
```

The `#[component]` macro injects a `__scope: &mut RenderScope` parameter. The `rsx!` macro generates calls to `__scope.create_element()`, `__scope.create_text()`, and `__scope.create_effect()` to build the DOM tree programmatically. No HTML strings are generated or parsed at runtime.

## Layout Stage

`RinchDocument::resolve_layout` is the whole of it, and it has **three** paths
rather than one. Which it takes is decided by two flags on the tree, and the
flags are the part worth knowing, because a change that dirties neither is a
change the pass will not see.

| flag | set by | what it buys |
|---|---|---|
| `layout_dirty` | a structural mutation, a text-content change, a viewport change, a decoded image, a **Taffy** style that actually changed, and a restyle that changes how text **measures** | the Taffy compute |
| `ifc_dirty` | a structural mutation, a `display`/`position` change, a `DisplayMode` change, a decoded `<img>`, a full restyle | the inline-formatting-context setup passes, including the measure of every atomic inline |

- **Neither dirty** — styles are resolved, dirty Parley layouts are rebuilt, and
  the pass returns. A `:hover { color }` costs this and nothing more; it is the
  reason the early return exists.
- **`layout_dirty` only** — Taffy runs over the existing IFC structure. Text
  measure contexts are refreshed incrementally, and the atomic inlines something
  changed under are re-measured from a dirty set.
- **Both** — the IFC structure is rebuilt from scratch and every atomic inline in
  the document is measured.

A decoded `<img>` is on the `ifc_dirty` list for a reason worth knowing: it is
how a newly loaded image reaches a detached `inline-block` box, which no other
invalidation in the table would have reached.

### Why a typography change is a layout change

`font-family`, `font-weight`, `font-style`, `line-height`, `letter-spacing`,
`word-spacing`, `text-transform`, `white-space`, `overflow-wrap`, `word-break`,
`line-break` and `text-indent` are not Taffy
properties, and neither is `font-size` for a box whose own sizes are in `px`. A
declaration change in any of them re-wraps the text and therefore moves the box
around it, so it sets `layout_dirty` even though no Taffy field changed
(`ComputedStyle::same_measured_text_inputs`, issue #678). That predicate is
deliberately narrower than the one that decides whether the shaped glyphs have to
be rebuilt (`same_text_layout_inputs`, issue #654): `color` is baked into the
glyphs and moves nothing, and keeping it out of the first list is what keeps the
cheap path cheap.

A transition or an animation writes `computed_style` directly rather than through
the cascade (through `SharedComputedStyle::make_mut`, which first copies a style
other nodes share, so a frame of one node's transition reaches no other node), so a `transition: font-size` frame reaches none of that gating on
its own; both ticks invalidate the text measure of the nodes they are
interpolating.

A `color` frame needs no new layout at all, and gets none (issue #679). The
colour of each run is a brush inside the shaped layout, so paint asks every text
range what colour its element computes now and draws the ranges that answer
differently from the build in the new colour (`paint::text::live_colours::LiveColours`); an
underline follows where it was `currentcolor`, and a wavy underline and an
inline element's background are read from their element's style on every paint.
The layout is rebuilt once, with no Taffy compute, on the frame the colour stops
moving, so a finished fade costs what a colour-only hover costs and later frames
recolour nothing (each paint still compares every range's colour with the one it
was shaped in). A span on a line cut by `text-overflow: ellipsis` follows too:
the cut keeps the lines and their text ranges and is made at paint (#1100).

### Why an atomic inline needs its own pass

An `inline-block`, `inline-flex` or `inline-grid` box is **detached from its
parent's Taffy child list** so the enclosing inline formatting context can
measure it as a Parley `InlineBox`. The root compute therefore never reaches it,
and three passes give one a size, all through `measure_inline_blocks`: the
`ifc_dirty` pass, which measures every atomic inline in the document; since
issue #661, a re-measure of the boxes a change actually reached
(`dirty_atomic_inlines`); and `resolve_percentage_inline_blocks`, which runs
after the root compute and is what lets a width that needs the containing
block's — a percentage, `fit-content`/`stretch`, or an `auto` width, which is
shrink-to-fit and so capped at that block (#658) — resolve against a containing
block that only has a width once the compute has run. The inline formatting
context around such a box is *measured* before that, and asked about widths
the box is never laid out at; a measure lines an `auto`-width box up at what it
contributes to the width asked about (`ifc::AtomicContributions`, #1476): its
max-content size, its min-content size, or the shrink-to-fit of the two. That
is what lets a container sized from its content — a flex item, a grid `auto`
track, a shrink-to-fit absolute box, another `auto` atomic inline — come out
narrower than the box, so the cap can bind. The min-content size is measured
only when a line narrower than the box asks for it, after the compute that
asked (a measure cannot start a compute), and the compute then runs again,
followed by the pass once more: a pass that found such a request is looked at
again after its compute (until no measure asks any more;
`ifc::MAX_INLINE_ROUNDS` only guards against a cycle), and one that found none is
followed by a single compute as before. A component
that declares `display: inline-flex` —
`Badge`, `Button` and the rest of the list in CLAUDE.md — is one of these
whenever it sits beside text rather than inside a `Stack`.

### Why an absolute box can need a second compute

Taffy lays an out-of-flow box out against its **direct parent**. CSS lays a
`position: absolute` box out against its *containing block*: the padding box of
the nearest positioned or transformed ancestor, or the viewport when there is
none. `crates/rinch-dom/src/out_of_flow/` closes the gap in two halves.

The **size** is baked into the box's Taffy style before the compute, so the
box's own children — a percentage child, wrapping content — are laid out inside
the right box. For the viewport that is known up front. For an ancestor it is
not: the ancestor's used size is what the compute produces. So a style site
bakes from the ancestor's last laid-out size, and after each root compute
`resolve_ancestor_absolutes` compares every absolute box whose containing block
is a non-parent ancestor with the size that ancestor now has, rewrites the ones
that differ and asks for another compute. An out-of-flow box sizes nothing
above it, so one extra compute settles it (one more per level of nesting, with
`calc()`'s fixpoint and its cap of 8). A box whose size does not depend on its
containing block is never rewritten. The counter is
`abs_containing_block_passes`.

The **position** is written as a parent-relative value, so `LayoutResult` means
the same thing for every node and paint, stacking, hit testing and the debug
protocol need no special case: the containing block's border, plus the inset
and margin, minus the offsets of the boxes between — plus those boxes' scroll
offsets, because a scroller between a box and its containing block does not
carry the box. A scroll runs no layout, so `NodeTree::mark_scrolled` writes
those positions again.

None of this touches a box Taffy already resolves — an absolute child of its
own positioned parent, the usual badge or close button. The size check iterates
only the boxes under a non-parent ancestor, a scroll re-places only when the
scrolled box lies between a corrected box and its containing block, and the
`abs_boxes_visited` counter reads 0 for a page of ordinary badges. A box under
a non-parent ancestor costs about 0.8k instructions per layout (the size
compare and the placement).

## Key Technologies

### rinch-dom

The custom DOM and layout engine built specifically for Rinch:

- **rinch-dom** - DOM implementation with Taffy layout, Parley text shaping, and a `Painter` trait for backend-agnostic rendering
- **VelloPainter** - GPU backend: records drawing commands into a Vello scene graph
- **TinySkiaPainter** - Software backend: rasterizes directly to an RGBA pixel buffer

### Stylo

Mozilla's CSS engine (from Firefox) provides:

- Full CSS specification support
- Efficient style computation
- Media query handling
- CSS custom properties

rinch converts each element's Stylo style into a typed `ComputedStyle`, which
layout and paint read. A node holds it as a `SharedComputedStyle` in
`Node::computed_style`: nodes whose styles are equal share one allocation (the
paragraphs of a page, the items of a list, every text node), so the field is
read like a `ComputedStyle` (`node.computed_style.display`) and written through
`node.computed_style.make_mut()`, which copies a shared style before changing
it, or replaced with `node.computed_style = style.into()`.
`RinchDocument::computed_style_sharing()` counts the nodes and the distinct
styles they hold.

### Taffy

A flexbox/grid layout engine that computes:

- Element positions (x, y)
- Element sizes (width, height)
- Flexbox alignment and distribution
- CSS Grid support

### Painter Trait

All rendering goes through the `Painter` trait, which abstracts over both backends:

```rust
pub trait Painter {
    fn fill(&mut self, fill: Fill, transform: Affine, brush: &Brush, shape: &PaintShape);
    fn stroke(&mut self, stroke: &Stroke, transform: Affine, brush: &Brush, shape: &PaintShape);
    fn draw_glyphs(&mut self, font: &FontData, font_size: f32, ...);
    fn draw_image(&mut self, image: &PaintImage, transform: Affine);
    fn push_clip(&mut self, fill: Fill, transform: Affine, shape: &PaintShape);
    fn push_layer(&mut self, blend: BlendMode, opacity: f32, ...);
    fn push_isolated_layer(&mut self, opacity: f32, ...); // never elided, even at opacity 1
    fn pop_layer(&mut self);
    // ...
}
```

**Each text run casts its own element's `text-shadow`** (#1048). The property
is inherited, so an IFC's text casts its root's list unless an inline element on
the way down declared another (`none` included). When every run casts the
root's list the text is drawn exactly as one list; otherwise each distinct list
is drawn through a mask that keeps it to the text casting it
(`paint::text::fragments::ShadowGroup`, the #829 visibility mask's per-range rule), every
shadow before any text, as for one list.

**Chrome paints shadow-then-text per text fragment** (#1060) — one text node's
stretch of one line — so a later fragment's shadow reaching back is drawn over
earlier text: in `<p style="text-shadow: -29px 0 blue">A<span>B</span></p>`
the shadow of `B` covers `A`, and with `text-shadow: 0 -60px` on a 60px line
the second line's shadow covers the first line, one text node or not (Chrome
155, measured). Within one fragment every shadow is under the text. This is an
inline formatting context's rule; a flex or grid item's own text (a text leaf)
is still painted in one pass however many lines it has. Chrome also splits a
fragment at a bidi boundary inside one text node and paints a line's fragments
in visual order; rinch does neither (#1675, pinned in
`tests/it/review_fixtures/review_1673_fixtures.rs`).

rinch keeps the one-pass order wherever drawing in Chrome's order would change
no pixel by more than 2 levels of 255 (`ORDER_TOLERANCE_LEVELS`), decided on
boxes (`paint::text::fragments::TextFragment::in_paint_order`). That covers the *order*
only: the one-pass path blurs all fragments of one shadow list as one mask,
the per-fragment path one mask a fragment, and where two adjacent fragments'
blurs overlap the two composites differ by up to about 10 levels whichever
order is chosen (as on main, review 2 of #1673). A fragment's text box is the
advance extent of its ink-bearing clusters (a space has none unless an
underline, line-through or wavy underline is drawn across it) by its line's
ascent and descent, moved with any `vertical-align` shift. A shadow's box is
that box moved by its offset and grown by its *visible* reach: how far its blur
can still change a pixel of the ink under it by more than the tolerance. A
shadow painted over a pixel or under it differs by at most its alpha times the
two colours' largest channel difference times the blur's coverage, so a
40%-black `0 0 4px` blur over `rgb(40, 40, 40)` text reaches about 2.3px, less
than a 14px space, and `Count: <span>3</span>` keeps one pass. A decorated
fragment is compared with every colour, since its underline has a colour of its
own. The bound is a half-plane's coverage at the text box's edge, which is
conservative: spans in highlighter colours under the same shadow (a 40%-black
blur over `rgb(28, 0, 207)` stays above 2 levels for about 3.95px, past a
3.91px space) still go per fragment, where the pixels measured differ by 1–5
levels. Only a shadow box overlapping an earlier fragment's text box — or, with
shadows of more than one colour, its shadow box — sends the IFC down the
per-fragment path, which draws each fragment's shadows and text through a mask
of its own; a blurred fragment's mask covers that fragment's clusters only. A
blurred shadow that reaches into the line above makes every line its own mask.
Ink past a glyph's advance or below its descent (an italic overhang) is not in
the box, so a shadow touching only that keeps the one-pass order.

A span's own list is ink of the root that draws it: damage, the paint prune,
the painted state and `layer_bounds` all count it.
A line that `text-overflow: ellipsis` cuts keeps its text ranges, so a span
there casts its own list too, up to the cut, and the "…" casts the block's
(#1065, #1100). Each
distinct list is a pass over the lines its text is on, and so is each fragment
of the per-fragment order. Those passes share one walk of each line they draw
(`paint::text::PaintText`, #1066): the line's positioned items are collected
the first time a masked pass draws it and kept for the rest of that paint,
with the byte each glyph's cluster starts at (`PaintLine::glyph_bytes`, built
the first time a pass needs it: a mask, a `vertical-align` span and a live
colour are all by byte). Since parley 0.12 a glyph run's glyphs come from
`GlyphRun::glyphs`, which walks only that glyph run; only a line an ellipsis
cuts is walked cluster by cluster, stopping at the cut. A paragraph with
no such passes keeps nothing: each of its passes walks a line into one reused
buffer. Parley 0.11.1's `Line::items` and `GlyphRun::glyphs` re-walked a run from its
start for every glyph run, and a pass each used to make a paragraph of 400
spans with different lists cost 19 ms against 2.4 ms for one shared list; it is
2.5–3.9 ms now (release, 800x600, software painter). A pass still visits every
glyph of the lines its text is on.

**A blurred `text-shadow` is a blurred mask** (#980, `paint/text_shadow/`).
Vello has no general blur, so wherever the software rasteriser is compiled in
(every desktop and Android build) the shadow — glyphs, underline, line-through
and wavy underline (#981) — is rasterised **once** into a coverage mask over the
part of it that can be seen, blurred by a separable Gaussian of standard
deviation `blur / 2` out to three of them, and handed to the painter as
`Painter::draw_alpha_mask`: the same mask to Vello (as an image) and to
tiny-skia (a solid fill through a pooled surface mask). Blurred masks are kept
between paints (32 MB, least recently used out), keyed by a hash of every call
that rasterised them in the terms that decide its pixels: each glyph by the
pixel the software painter rounds it to, a decoration to a quarter pixel. The
mask is always rasterised at the text's true position. A repaint of a shadow
that is wholly on screen and unchanged, or has moved by whole pixels, or by a
fraction that moves none of its glyphs to another pixel, rasterises nothing; a shadow the surface, a clip or the damage crops is
rasterised again whenever the crop moves relative to it (a line scrolling
across a scroller's edge), and so is any shadow whose text or style changed.
`text_shadow_masks_rasterised` counts what a paint rasterised. The Vello-only
build (`embed` without `software-renderer`) has no rasteriser and draws a
kernel of copies in `BlendMode::Plus` layers inside one
`push_isolated_layer`: 13 taps, a 5-tap cross or none, chosen by the shadow's
own glyph count against `TAP_GLYPHS_PER_SHADOW`, with `TAP_GLYPH_BUDGET` as a
per-paint crash guard. Cost: `dom::text_shadow_paint` in the Perf job, 40
paragraphs of 14px text at 800x600 with `0 1px 4px` — `paragraphs_40` repaints
from the cache (61M instructions in CI), `paragraphs_40_cold` rasterises every
visible mask.

Application code never interacts with the Painter directly. Cargo features decide which backends a build carries, and a `gpu` (or `gpu-renderer`) build picks one of its two when the window opens (see below).

### Vello (GPU Backend)

A GPU-accelerated 2D graphics library (enabled with `features = ["gpu"]`):

- Scene graph-based rendering
- Efficient batching
- High-quality anti-aliasing
- Path rendering (beziers, fills, strokes)
- Text rendering with proper shaping
- Requires wgpu (Vulkan, Metal, DX12, or WebGPU)

### tiny-skia (Software Backend)

A CPU-based rasterizer, carried by every `desktop` (or `windowing`) build: the only backend without `gpu`/`gpu-renderer`, and the fallback with it:

- Direct pixel rendering to an RGBA buffer
- Presented via softbuffer (no GPU required)
- Dirty region caching — only changed areas are repainted
- Subtree pruning — nodes outside the dirty region, or outside the window, are skipped
- Works in headless environments, CI, containers, SSH sessions

## Rendering Backends

### Choosing a Backend

Your `Cargo.toml` decides which backends the build carries:

```toml
# GPU, with software as the fallback (the default, recommended for most apps):
rinch = { version = "…" }
rinch = { workspace = true, features = ["desktop", "gpu"] }  # in this workspace

# Software only (no GPU required; a smaller binary and a shorter build than
# the GPU one: 31.4 MB against 39.3 MB, about 276 s less release build time):
rinch = { version = "…", default-features = false, features = ["desktop"] }
rinch = { workspace = true, features = ["desktop"] }  # in this workspace
```

`gpu` is one of `rinch`'s default features; the workspace dependency is
declared `default-features = false`, so a member lists it.

A `gpu` (or `gpu-renderer`) build then chooses when the window opens (`crates/rinch/src/shell/renderer.rs`): `App::renderer(Renderer::Auto)`, the default, tries the GPU and presents with software when it will not start; `Renderer::Gpu` panics instead; `Renderer::Software` skips the GPU. The `RINCH_RENDERER` environment variable (`auto`, `gpu`, `software`, `cpu`) overrides the app's choice. An app that configured the GPU device itself (`gpu_config` / `external_gpu`) always presents on the GPU. The details are in [Rendering Backends](../guide/windows.md#rendering-backends).

### GPU Rendering Flow

```rust
// Simplified GPU rendering flow
fn paint_gpu(&mut self) {
    let scene = self.app.build_scene(scale, size);
    self.renderer.render_to_surface(&scene, &params, &surface);
}
```

### Software Rendering Flow

```rust
// Simplified software rendering flow
fn paint_software(&mut self) {
    let (pixels, w, h) = self.app.build_pixels(scale, size, &layers);
    // pixels are blitted to the window via softbuffer
}
```

The software renderer includes **dirty region caching**: when only a small part of the UI changes (e.g., cursor blink, hover feedback), only the affected rectangular region is cleared and repainted. Nodes outside the dirty region are skipped entirely during the paint traversal.

Every dirty node contributes two rects: its current box, grown by how far its own outset `box-shadow`, `outline` and `text-shadow` reach (an inset shadow paints inside its padding box), and the rect it was **last painted** in. The second is summed up the box-tree chain from what each node was last painted with — `Node::prev_layout` and `Node::painted` (own ink reach, own transform), parent-relative, written only by the paint that consumes the region (`NodeTree::consume_paint_dirty`: the software frame, a full repaint and a GPU scene build alike). So the old pixels are found however many layout passes ran between two paints, when an ancestor moved rather than the node, and when a box moved *and* dropped its shadow, lost a child or changed its transform in the same frame; a removal records the painted rect of every node it takes out. A positioned box (`absolute`, `fixed` or `relative`) that moved is also grown by its whole painted subtree's reach, which carries an untouched overflowing child with it. That is what lets an editor keystroke, a caret move or a dragged absolute panel repaint a region instead of the whole window. Once the region reaches half the surface (`FULL_REPAINT_FRACTION`) it stops being measured and the frame repaints in full.

The region is the union of the changed *nodes'* rects, so anything painted **outside** the node tree has to contribute its own. The drag ghost is the one such overlay: it is blitted into the framebuffer after the document paint, so `RinchApp` remembers the rect it covered and folds that into the next frame's dirty region — otherwise the frame that stops drawing the ghost would never clear where it had been, leaving it stuck on screen (issue #173). The GPU backend rebuilds the whole Vello scene every dirty frame and so has no equivalent case.

## Incremental Updates

When content changes, the pipeline can skip unchanged stages:

1. **Style cache** - Styles are cached per element selector
2. **Layout cache** - Layout is only recomputed for affected subtrees
3. **Scene diffing** - Only changed primitives are re-rendered

## Performance Characteristics

| Stage | Complexity | Caching |
|-------|------------|---------|
| DOM Build | O(n) | Incremental (surgical updates) |
| Style Resolve | O(n x rules) | Selector cache |
| Layout | O(n) | Subtree cache |
| Paint | O(visible) | Dirty region caching (software) |
| GPU Render | O(primitives) | GPU buffers (GPU mode) |

## Web Backend

The pipeline above is **desktop-only**. The web backend (`ui-zoo-web`) takes a completely different path:

```
#[component] + rsx! → DOM construction code → WebDocument (web_sys) → Browser-native DOM
```

On the web, `WebDocument` implements `DomDocument` using `web_sys` to create real browser DOM elements. The browser handles style resolution, layout, painting, and compositing natively. No Taffy, Parley, Stylo, Vello, or wgpu are needed for the web backend, resulting in a much smaller WASM binary.

## The frame clock

Every shell must send `PlatformEvent::AboutToWait` once per iteration of its
event loop. It is not an optimisation and it is not optional: it is the only
place `RinchApp` advances CSS transitions and CSS animations, marks the scene
dirty when either moved, resolves the dirty state the input handlers
deliberately leave for it to batch, and drains the focus requests effects
raise. The winit shell sends it from `ActiveEventLoop::about_to_wait`; the
Android shell sends it from `android_frame::pump_frame`, once per 16ms poll;
`embed::RinchContext` sends it from `update`.

A shell that omits it does not look broken. Every screen still paints and every
un-animated control still works — but a transitioned property is sampled once,
at the instant the transition starts, which is its *old* value, and stays there
for ever, while un-transitioned properties on the same element apply
immediately. A bottom sheet then answers a tap by becoming pointer-active
without moving: open, invisible, and covering the screen.

Turning the clock is only half of it. A transition on a paint-only property —
`opacity`, `transform`, a colour — marks its node `PAINT`-dirty and nothing
else, so `has_pending_layout()` stays false and no `RequestRedraw` is raised. A
shell decides whether to present from `RinchApp::scene_dirty`, which
`AboutToWait` sets whenever a transition or an animation moved; a shell that
does not consult it turns the clock in private, and the surface keeps the frame
from before the change until something unrelated forces a present.

And `scene_dirty` is set for every tick that had something to tick, not only
for ticks after which something is still running. A transition that *finishes*
on a tick applies its end value and then reports nothing active — and on a
shell whose first paint after the change is slower than the transition is long
(Android's is around 300ms against a typical 220ms), that is the only tick the
transition ever gets.

## Starting a transition

Turning the clock is what advances a transition; style resolution is what
starts, retargets, reverses or cancels one. `transition::start_transitions`
implements css-transitions-1 §3, "Starting of transitions", against the
properties the style differ found a change in:

| The running transition | What happens |
|---|---|
| none | start from the before-change value over the declared duration (§3 item 1) |
| its end value still equals the after-change value | **left exactly as it is** — same endpoints, same clock |
| it has already reached the after-change value | cancelled; nothing is started (§3 item 4.1) |
| the combined duration (`duration + delay`) is zero or less | cancelled; nothing is started (§3 item 4.2) |
| the after-change value is the value it would reverse back to | cancelled, and a **shortened** reversal started (§3 item 4.3) |
| anything else | cancelled and restarted from the current interpolated value, over the full declared duration (§3 item 4.4) |

The second row is the one that is easy to get wrong, because the caller diffs
the node's `computed_style` — which holds the **interpolated** value while a
transition runs — against the freshly resolved target. Every restyle of a
transitioning node therefore *looks* like a change, and rinch used to restart
the transition on each one with a brand new clock (#652). A declared 150ms
animation then ran for as long as restyles kept arriving, its duration a
function of how much else on the page happened to be animating; with `ease`,
which is slow near t=0, each restart advanced the value by a sliver and the box
crawled toward its target instead of arriving.

A property whose transition was left alone is still reported as *transitioning*
to the caller. That is what tells style resolution to write the interpolated
value back over the after-change style it has just assigned wholesale — without
it the box would snap to its end value for one frame, which is all #489 needed.

**A reversal is shortened.** A reversal taken when the transition is half way
*there* is half as much travel back, so it gets half the duration and lands on
its old start value at the moment the cancelled transition would have reached
its end value — the behaviour a hover in and straight back out depends on. The
factor folds the running transition's own factor back in
(`|f·progress + (1 − f)|`), so reversing a reversal is measured against the
declared duration rather than compounding toward zero.

Note that it keys on **progress**, not on elapsed time. Under `linear` the two
coincide, so reversing a 150ms transition after 75ms takes 75ms. Under `ease` —
which is what every transition in `rinch-components` declares, and `linear` what
none of them do — the output at input 0.5 is 0.8024, so the same reversal takes
**120.4ms**. It has to: 80% of the distance has been covered and 80% of it has
to be covered again.

**The delay is not shortened with it**, unless it is negative. A negative
`transition-delay` is an offset into the curve, so a shortened curve is entered
proportionally further along; a nonnegative one is a wait before the curve
begins, and the spec uses it as declared. `HoverCard` is what this protects: its
close direction carries `transition-delay: 150ms` as a grace period for moving
the pointer onto the card, and scaling that with the factor would halve the
grace period for anyone who leaves part way through the fade-in.

**Every easing function eases** (#1564), in transitions and `@keyframes`
alike, a keyframe's own `animation-timing-function` included:
`cubic-bezier()` and its keywords, `steps(<n>, start | end)`,
`step-start`/`step-end` and `linear(<stops>)` with percentage positions
(`transition::types::TimingFunction`; `steps()` and `linear()` used to run as
plain `linear`). A step function reads CSS Easing 2's **before flag**, set in
the before phase going forwards and the after phase going backwards, so
`steps(4, start)` shows its `from` value through a backwards-filled delay and
at the end of a `reverse` run. A transition fills its delay the same way (its
easing at 0 with the flag), so `linear(0.5, 1)` sits half way through it, and
a reversal taken there is shortened by that output. An iteration's start and end are eased too (the
first interval at distance 0, the last at distance 1), not snapped to the
keyframe there: `steps(4, start)` begins a step in and `linear(0, 0.5)` ends
half way. A reversal's shortening reads the stepped output, so reversing
`steps(4, end)` at 600ms takes half the duration. The `jump-*` step positions
parse since stylo 0.21 (#1581; with 0.11 a declaration naming one was dropped).

**A `transform` is interpolated as a function list, not matrix entry by entry**
(#414). A computed transform keeps the list it was composed from
(`TransformValue::functions`), and `transition::transform::interpolate_lists`
interpolates it the way Chrome does: functions that pair by type interpolate
their arguments (`rotate(0deg)` → `rotate(90deg)` is `rotate(45deg)` half way,
full size), a shorter list — `none` included — is padded with identity
functions, and from the first pair that does not match, the rest of both lists
is composed and interpolated by Chromium's 2D decomposition (translation,
scale, shear and the shorter way round for the angle; a singular matrix flips
half way). Lerping the six matrix entries, which is what rinch did before,
gives the right angle with a uniform scale of `cos(Δθ/2)`: a 90° turn shrank to
71% at its midpoint and a 180° one to a point. Two consequences: the
interpolated value is itself a function list, so a reversal or a retarget goes
on pairing by function; and "did the transform change" compares the lists, so
`rotate(0deg)` → `rotate(360deg)` is a change and spins. So is `none` →
`rotate(0deg)`, and any pair of lists of different lengths: the padding is how
they interpolate, not a sign they are equal. Chrome starts an invisible
transition there, and so does rinch since #2724, so `rotate(0deg)` → `none`
stays a stacking context until its run ends. `@keyframes` stops go through the
same code.
`tests/it/scroll_and_transforms/transform_interpolation_tests.rs` pins it against Chrome 153's
`getComputedStyle` numbers.

**The 3D transform functions are drawn flat** (#405). rinch paints in 2D, and
every 3D function but `translate3d` used to compute to the identity — so
`rotateZ(45deg)`, the same rotation as `rotate(45deg)`, did not rotate. Now a
list holding `rotateX`/`rotateY`/`rotateZ`/`rotate3d`, `scaleZ`/`scale3d`,
`translateZ`, `matrix3d` or `perspective()` is composed as 4×4 matrices and the
result is projected the way Chrome draws an element with no `perspective` or
`preserve-3d` ancestor: applied to the plane `z = 0`, divided by `w`, the
resulting `z` dropped. So `rotateX(60deg)` squashes the box to half its height,
and `perspective(100px) translateZ(10px)` magnifies it by 100/90. A plane at or
behind the viewer (`w <= 0`, `perspective(10px) translateZ(20px)`) is neither
drawn nor hit, as in Chrome — it flattens to the zero matrix `scale(0)` gives.
So is a box whose 4×4 is **singular** (`scaleZ(0)`, `scale3d(1, 1, 0)`, a
`matrix3d()` with a zero column), although its flattening may be invertible —
`scaleZ(0)` flattens to the identity — and its subtree with it, a `position:
fixed` descendant aside, as for a hidden backface below (#1051). The cut
is where Chrome 153's is, measured: a determinant that is not a normal `f32`,
so `scaleZ(1e-20)` is still drawn and `scaleZ(1e-38)` is not. (Chrome's
`getBoundingClientRect()` still reports the flattened rect for such a box.)
Only the
**composed** matrix is flattened — `rotateX(90deg) scaleY(2) rotateX(-90deg)` is
the identity, where flattening each function would draw a line. For
interpolation every `rotate*` is one primitive (a common axis lerps the angle,
two axes slerp a quaternion the shorter way), `perspective(d)` interpolates
`1/d`, and `matrix3d()` pairs with `matrix3d()` but not with `matrix()`.
`tests/it/scroll_and_transforms/transform_3d_tests.rs` pins all of it against Chrome 153. What is **not**
Chrome's: the `perspective` and `transform-style` *properties* are not
implemented at all, so a parent's `perspective` does nothing; a transform whose
`w` depends on x or y (`perspective(200px) rotateY(30deg)`, a trapezoid in
Chrome) is drawn with those terms dropped, since no affine draws a trapezoid. A
mismatched remainder holding a 3D function is decomposed as Chrome decomposes
it, as a 4×4 (translation, scale, shears, perspective, a quaternion), and only
the interpolated result is flattened (#989).

`transform-origin`'s z component is applied before the flattening — a list is
composed as `M · T(0, 0, -z)` and flattened, and paint applies the x and y about
the flattened matrix as before — so `rotateY(45deg)` about `50% 50% 100px`
lands where Chrome's does. `backface-visibility: hidden` hides a box whose
**own** transform turns its back to the viewer (the `(3, 3)` entry of the
inverse 4×4 is negative, Chrome's test): it composes to the zero matrix, so it
and its whole subtree are neither drawn nor hit, a `position: fixed`
descendant included: the transformed box is its containing block (#1372). A mirror (`scaleX(-1)`) is not
a turn, and a child under a turned parent is judged by its own transform alone,
as in Chrome without `transform-style: preserve-3d` (#997).

One thing rinch does **not** implement from §3: the **transitionability**
precondition, which appears in item 1 and again in item 4.2: a pair of values
that cannot be interpolated — `auto` against a length, or a sizing keyword —
still gets an `ActiveTransition`, which then idles for its whole duration
because `AnimatableValue::interpolate` answers `None` for it. The property snaps
either way; cancelling instead would only save the idle ticks. A length against
a percentage **is** interpolable, as a `calc()` whose length and percentage
parts each go their own way (#767; `ComputedStyle` holds that `Calc` for sizes,
margins and length-percentages alike). Whether a transition *starts* for such a
pair is the differ's call (`transition/diff.rs`): `background-position`
compares the computed values (`diff_lp_exact`), `padding-*` compares pixels with
a percentage read as 0 (`diff_lp`), and `width`, `height` and `margin-*` start
one only between two lengths (`diff_dimension`, `diff_lpa`), so a
length-to-percentage change there applies at once.

**Item 3** is implemented (issue #693): a running transition whose property has
stopped matching `transition-property` is cancelled on the next cascade of its
node, whether or not the property also changed on that restyle, and the
after-change value stands. It used to be left running, so the box snapped to the
target on the restyle and jumped backwards on the next tick. It is also what
makes a delayed `visibility` hide safe to reopen through (see
[Components](../guide/components.md)).

## The before-change style, and who has one

Everything above assumes there *is* a before-change style to leave. §3 only runs
for a node that has one, and in rinch that is one bool on the node:
`has_been_styled`, set by `apply_stylo_styles_to_taffy` the first time the node
is cascaded. With it clear, the resolved style is assigned wholesale and no
transition is considered — which is what makes a freshly mounted element appear
at its final size instead of animating to it.

Two rules keep that flag honest, and they are the same rule read from the two
ends:

- **A node outside the document is never styled**, so it never acquires the flag
  (#651/#668). `resolve_styles` drops a `style_roots` entry whose node is not
  connected to `tree.root_id`.
- **A subtree that leaves the document loses the flag**, and any transition or
  animation running on it is cancelled (#699).
  `RinchDocument::detach_subtree_styles` does all three, for the whole removed
  subtree. Five places in `dom_impl/` (`tree.rs`, `content.rs`) write `parent = None`
  and four call it: `remove_node`, `remove_child`, `replace_node`'s displaced
  `old`, and `set_text_content` on an element with children, which orphans every
  one of them without freeing the slab. The fifth, `set_inner_html`, is safe by
  destruction — `NodeTree::remove_subtree` frees the entries and drops both
  animation maps with them.

Without the second, a node styled while it was connected, then detached, keeps
the flag *and* the `computed_style` it had in the document. If an ancestor's
class changes while it is out, its re-insertion resolves to a different value,
§3 sees old ≠ new on an already-styled node, and the box animates in from a
style the user never saw. A browser does not: a removed element is not rendered,
it has no before-change style, and re-insertion is a first style.

What the detach **does not** touch is the `computed_style` itself, or the shaped
`text_layout`. A detached node still reads back as it last did in the document —
`dom_tree(root_id: <a detached id>)` depends on that, and so do the staleness
gates that decide whether a re-inserted subtree needs re-shaping. The flag is
what the transition reads; the value is what everything else reads.

A **move** is not a detach. `append_child`, `insert_before` and `insert_child`
unlink a node from its old parent with the same lines `remove_child` uses, but
the node is back in the document before the call returns, so it never stopped
being rendered and a mid-flight transition goes on running — which is what a
keyed `for` reorder depends on, since it moves rows with `insert_after`.
A move **within one parent** is not re-cascaded either (#914): its ancestor
chain is the one it was styled against, and the selector flags on the parent
restyle it when a positional selector (`:nth-child`, `+`, `~`, …) can see the
move. Nor does it drop its own shaped text — only the inline formatting context
it was a member of, if any. A move to another parent re-cascades the subtree.

**Unless the destination is itself detached** (#702). A mounted node moved into
a parent that is not connected to `tree.root_id` has left the document while
keeping a parent, so it fails the `parent = None` test the four detach routes
share — and #696 established that connectivity, not the parent field, is the
question that matters. Splice that parent in somewhere else later and the node
animates in from its pre-move style, which is #699's symptom by a fifth route.
`detach_subtree_styles_if_moved_out` is the answer, at **four** sites: the three
move verbs and `replace_node`, which splices its incoming `new` into `old`'s
parent and is a move out whenever that parent is detached.

Two guards decide, and the order matters. The destination must **differ from the
old parent** — a move within one container cannot change whether the child is
connected, because the child's reachability *is* its parent's — and the child
must already **have** a parent, since a node created moments ago cannot be a
move. Only a reparenting move reaches `depth_if_connected`, the same O(depth)
walk #696 filters `style_roots` with.

Counted, on 500 of each shape:

| workload | helper | walks | resets | nodes reset |
|---|---|---|---|---|
| rows built straight into their final parent | 0 | 0 | 0 | 0 |
| keyed reorder, each row to the front | 499 | **0** | 0 | 0 |
| rows reparented into a second connected list | 500 | 500 | 0 | 0 |
| **`rsx!` component sites**, 20 nodes each | 500 | 500 | 500 | **10,000** |

The keyed reorder is the hot path and it never walks. The last row is the one to
know about: `rsx!` does **not** build a component site by appending fresh nodes
into their final parent. `component_codegen` puts a site's children into a
`<template>` attached to nothing (#719) and `Component::render` adopts them into
a root that is *also* still detached, so every adoption is a move into a detached
parent — it walks, and it takes the whole subtree reset. The reset is
semantically a no-op there (a node created moments ago is already unstyled, with
empty transition and animation maps) and the cost does not show: best of 40,
release, three alternated rounds, the build *with* the helper was the faster of
the two every time. Say "a node appended straight into its final parent pays
nothing", not "building a tree pays nothing".

One behaviour change follows, and it is narrower than it looks. A node that is
mounted and **still connected** when it is moved into a detached parent, and
adopted straight back out in the same pass, loses its running transitions and
restarts its animations — a browser never sees that intermediate state, because
its style recalc is batched to the end of the task. The component *re-render*
path does not reach it (`reactive_component_dom` removes the old output first, so
#699 has already reset that subtree); handing a component a handle that is
mounted elsewhere and still connected does.

`display: none` is not a detach either, and it does not need to be. §3's
question is not *is this node in the document* but *is it being rendered*, and
a hidden node is not — nor is anything inside one, since `display` does not
inherit and a box under a hidden wrapper computes `display: block`. So the flag
is only half the answer, and the cascade asks the other half directly (#703):
before starting a transition, `is_rendered_for_transition` checks the node's
display **before** the change as well as after, then walks its ancestors. A
style change made while an element is hidden lands on it outright, the way a
browser applies one, so the element is already at its new value when it is
shown. In the other direction, an element that stops being rendered has its
transitions cancelled, and so does everything under it — a descendant's own
cascade need not run at all when an ancestor is hidden.

Three things about that are worth knowing.

- **It reads the old display, not just the new one.** A single class write can
  un-hide a box and retarget it at once. At that cascade the new display is
  already `block`; only the old one says there was nothing to transition from.
- **`was_hidden` exists because parents cascade first.** An ancestor restyled on
  the same pass is carrying its *new* display by the time a descendant is
  reached, so the pass records the nodes it found hidden as it goes.
- **`visibility: hidden` is rendered.** The box is generated, laid out and takes
  up space; it has a before-change style and its transitions run. Folding it in
  here would be wrong, and invisible in every `display` fixture.

The walk is O(depth) and sits at the last gate before a transition starts —
after `diff_animatable` has found an animatable change on a node that declares a
`transition` — so a node with neither never pays for it.

**This caught a shipped component, and the rule it puts on the library is worth
stating on its own: an overlay that animates must stay rendered.** Animate
`opacity`, `visibility` or `transform`; never toggle `display`. A `display` flip
cannot transition on **either** backend — a browser refuses it for the same
reason, which is why `@starting-style` and `transition-behavior:
allow-discrete` exist — and `rinch-components` ships one stylesheet to both.

The `Drawer` was the one component with it backwards (issue **#751**): its root
carried `display: none` while closed and its panel carried
`transition: transform`, and one reactive effect un-hid the root and retargeted
the panel in a single pass, exactly the shape above. So its 300ms slide-in ran
on desktop only until this change, and had never run on `rinch-web` at all. Its
closed state is `visibility: hidden` now, which is where `Popover` already was —
hidden, still **rendered**, and — once its close has run — out of paint, hit
testing and the Tab order on both backends. Since issue #759 the close holds the
root `visible` for the panel's 300ms slide-out (a delayed `visibility`
transition), so for those 300ms it still paints, takes clicks and is tabbable,
as in a browser.

The blast radius is wider than "a control restyled in an inactive tab":
**any component that un-hides an ancestor and retargets a transitioned property
in the same style pass** loses its animation. `Modal`, `Notification`,
`Tooltip`, `Select`, `DropdownMenu`, `Tabs` and `Stepper` are audited one
fixture each in `crates/rinch/src/app/tests/overlay_animation_audit_tests.rs`, against
the rule "a transitioned property that changes on the reveal pass must have a
transition running" — which is the only form of the assertion that
discriminates, since "zero transitions ran" is what the *bug* looks like.

**The reactive helpers rest on this now, and no longer on a second mechanism of
their own.** `show_dom`, `match_dom`, `for_each_dom_typed` and the component
re-render effect used to call `NodeHandle::clear_animations()` before
`remove()`, which wrote an inline `transition: none; animation: none` over the
whole subtree — and nothing ever took it off, so a branch hidden once could
never animate again (issue #704). It also hid the detach reset: through one of
those helpers, deleting `detach_subtree_styles` changed nothing observable. The
method and all five call sites are gone. Every one of them was
`clear_animations(); remove();` and `NodeHandle::remove` is
`DomTree::remove_node`, the first of the five routes listed above; on
`rinch-web` the browser already cancels a removed element's transitions and
treats re-insertion as a first style. **A removal path must not write styles**:
the node outlives the removal, so anything stamped there is permanent.

### The page-load guard arms transitions, and only transitions

`has_been_styled` is per node. There is a second, whole-document suppressor
beside it: `Animations::transitions_enabled`, false at construction and set at the
very end of the first `resolve_layout` ("Enable transitions after first layout
completes", `layout_engine/mod.rs`). `has_been_styled` alone would not do the job,
because a tree is cascaded more than once before its first layout — appending a
`<style>` element to the document restyles every element its rules reach there
and then (`flush_stylist`, #884), so a component that appends its own stylesheet after
building its markup leaves every node already styled, and the next rule it loads
is a *change* on an already-styled node. Without the flag that is a transition
running on page load. `recompute_all_styles_full` forces the same flag off for
the duration of its re-cascade, for the same kind of reason: a theme change
applies instantly rather than every element transitioning from the old palette
to the new one.

**Neither rule is about animations, and since #762 neither reaches one.** A
`@keyframes` animation has no before-change style to be wrong about — it does
not interpolate from a previous style, it plays its own — and a browser runs one
on the very first frame the element exists. The animation half of
`apply_stylo_styles_to_taffy` sat inside the same `if` as the transition half,
and two faults followed:

- **An animation present in the first frame never started.** Nothing re-cascades
  those nodes afterwards, so it was simply gone. On desktop the first resize or
  scale-factor event happens to re-cascade the tree and the spinner starts,
  which is why this went unnoticed; an embedded `RinchContext` at a fixed size
  gets no such event and kept a dead spinner for the life of the context.
- **A theme change stopped every animation in the document, permanently.**
  `recompute_all_styles_full` cleared `tree.animations.active_animations` and re-registered
  none, because the flag it had just forced off was the gate. Toggling dark mode
  killed every `Loader`, `Skeleton`, `Progress` stripe and spinner in the app.

So the animation block reads no flag, and `recompute_all_styles_full` no longer
clears the map. The re-cascade it runs is what reconciles it:
`animation::start_animations` matches a running animation **by name**, keeps its
clock — `start_time_ms`, `paused_elapsed_ms`, `play_state` — and drops one whose
declaration the new sheet no longer carries. On this pass, as on every cascade
of an animated node (#766), a kept animation takes everything else afresh: the
`@keyframes` rule is looked up again and the animation dropped if it is gone,
the stops are re-extracted when the rule or a base-style input they read
changed, and the duration and delay come from the new declaration.

Preserving rather than restarting is what a browser does, measured in Chrome
150.0.7871.100 by replacing a `<style>` element's `textContent` under a running
`animation: … 10s linear infinite` and reading `Element.getAnimations()`:

| The swap | `getAnimations()` | `currentTime` | effect |
|---|---|---|---|
| identical rules, one unrelated declaration changed | 1 | **unchanged** | unchanged |
| same `animation-name`, changed `@keyframes` body | 1 | **unchanged** | **new** keyframes, applied at once |
| `@keyframes` deleted, declaration kept | **0** | — | back to the base style |
| `animation` declaration deleted | **0** | — | back to the base style |

rinch matches all four on the theme path. Rows 2 and 3 took the refresh, and
row 3 is worth a sentence because an earlier revision of this page called it
unreachable: the theme sheet is replaceable and can carry `@keyframes` — rinch's
own `generate_theme_css_string` puts component keyframes in it — so a new theme
can drop one, and keeping the entry whole left that animation running where
Chrome 153 cancels it. A later measurement in Chrome 153.0.8010.36, under a
seeked `currentTime`, added three more rows the refresh also matches:

| The swap | Chrome 153 |
|---|---|
| `animation-name` `k` → `k2` | a **new** animation, `currentTime` 0 |
| `animation-duration` 10s → 20s | same animation, `currentTime` 3000, progress 0.15 |
| a panel shown by the theme, which also moves `font-size` 10px → 40px under a `1em → 11em` spinner | width 80px at 1000ms |

The refresh is not scoped to this pass (issues **#766**, **#780**, **#781**).
Every cascade of an animated node — a class change, a hover, a `<style>`
appended (whose `@keyframes` takes `flush_stylist`'s whole-document re-cascade,
#884), a viewport change that flips a `@media` block holding a `@keyframes` —
keeps a running animation's clock and nothing else, as CSS
Animations 1 §3 says and Chrome 156 does: a new `animation-duration` or
`animation-delay` re-times it around the kept `currentTime`, a redefined or
newly winning `@keyframes` body plays at once, and a rule that is gone cancels
it. Repeated names match by position from the end, so `k 10s, k 20s` stays two
animations. `ActiveAnimation::stop_inputs` holds the rule's declaration blocks
and the base-style inputs the authored stops **read** when they were extracted
— the element's `font-size` for an `em`, the root font size for a `rem`, the
element's `color` for a `currentcolor`, the parent's for `color:
currentcolor` — and the stops are re-extracted only when one of those moved.
So a node cascaded while it animates pays a keyframes lookup, a pointer compare
per keyframe and a re-read of its implicit values per animation, and a hover
that changes `color` under a `transform` spin extracts nothing. Keying on every
input instead, whether a stop read it or not, cost 500 spinning rows +3.2% on a
body colour change and +6.1% on a colour hover (review of #2049, Callgrind);
`rinch-bench`'s `animated_list_color` keeps this path under the Perf job. The
root font size is `<html>`'s (#2058), and a `font-size` stop's `em` or
percentage is the parent's.

**A keyframe is computed at each sample** (#2056): `em` against the element's
*animated* `font-size`, `currentcolor` against its *animated* `color` (an
implicit stop whose base value is `currentcolor` included), and `rem`, a
`font-size` `em` and `color: currentcolor` against the root's and parent's
values as they are at the sample. `animation::rebase_node_stops` does it, in
the cascade (end of `start_animations`) and in every tick: it compares only
the inputs the stops read, so a stop that reads none costs nothing, and an
`em` stop beside a `font-size` animation is resolved again on every sample
from the rule `StopInputs` holds. A transition does not start on a property an
animation with an effect (running, paused, filling) animates, and an animation's implicit stop is the cascaded
value, not a transition's sample (#2059). The element's own `!important`
declarations win over its animations, which run on without changing those
properties (#3958; `docs/internals/reactive-rendering.md`).

An **implicit keyframe** — the `from` or `to` Stylo generates for a rule that
lacks one, and any property an authored `from`/`to` leaves out — is the
element's base value for exactly the properties the rule animates (Web
Animations' neutral keyframe), and it is re-read from the base style on every
cascade (`keyframes::refresh_implicit_values`), the layout properties among
them (`width`, `height`, `padding-*`, `margin-*`, `border-*-width`,
`font-size`, the border colours: #767), so `to { width: 200px }` on a 100px box
gives 150px at 50%, and 150px at 75% once the base is set to 0 mid-animation.
It used to carry a fixed list (opacity, background colour and position,
colour, transform), so a `to`-only
`transform` spin pinned the element's `color` at the value it had when the spin
started, and a `to { background-color }` fade kept fading from the background
the element no longer had.
`crates/rinch-dom/tests/it/animation_and_transition/animation_restyle_refresh_tests.rs` pins those routes;
`crates/rinch-dom/tests/it/animation_and_transition/full_restyle_animation_refresh_tests.rs` pins every row.

**A finished one-shot animation does not replay on a theme toggle** (issue
**#783**). Until #783, an animation with a finite iteration count and no
`forwards` fill was removed from `tree.animations.active_animations` once it completed, so
the full restyle — or any later cascade of the node — found no entry of that
name and minted a new one from t=0. Chrome does not replay it. The finished
entry is now kept as a settled marker (below, beside #782's fill), which the
re-cascade finds by name and applies nothing for. The one finite iteration count
rinch ships is the theme's `prefers-reduced-motion` rule (`animation-duration:
0.01ms; animation-iteration-count: 1`), so under reduced motion every
component animation is one of these.

An animation's clock starts at the first frame that renders its element, as in
a browser (#768). The cascade that mints it — `append_child`, for a freshly
appended element, which can run long before the frame — leaves it **pending**
(`ActiveAnimation::pending`): it samples t = 0 whatever the clock says, and
`resolve_layout` sets its start to the frame's time
(`NodeTree::start_pending_animations`). Before that the clock began at the
cascade, so the first frame was already some milliseconds in, and under load a
short animation could finish before the frame that should have been its first.

`crates/rinch-dom/tests/it/animation_and_transition/animation_start_gating_tests.rs` is the pin, and its
module doc carries the measurement above plus a table of which fixture kills
which mutant — including the two results that are easy to get wrong by
reasoning: no animation fixture moves when the flag is removed from the
transition gate, and "a transition declared before the first layout does not
run" does **not** distinguish the flag from `has_been_styled`, because on a
first cascade both suppress.

## A hidden element's `@keyframes` animations

`@keyframes` is the same question with a stricter answer and a second consumer,
and it took its own change (issue #747).

The answer is stricter because css-animations-1 §3 does not merely refuse to
*start* something on an element that is not being rendered: such an element has
no animation effect at all, and showing it again starts a **new** animation from
the beginning rather than resuming the one it had. So rinch drops the
`ActiveAnimation` entries rather than parking them, and starts fresh ones on the
way back.

The second consumer is the frame clock. A transition self-limits — it has a
declared duration and dies after it — but `animation: … infinite` does not, and
`AboutToWait` schedules another frame whenever `tree.animations.active_animations` holds an
animation that is not paused. An animation left running on something nobody
paints therefore keeps a desktop app rendering at full rate indefinitely: a `Loader` in a closed panel
or an inactive tab, with nothing on screen moving. That is why parking the
entries was not an option, and it is the same symptom #699 fixed for a *removed*
`Loader`.

Three sites do it, all in `apply_stylo_styles_to_taffy`:

- **Nothing starts on a node that is not rendered.** `animation_is_rendered` is
  the transition gate's ancestor walk asked of the state *after* the cascade —
  "is it rendered now" — so it takes no old display and no `was_hidden` list.
  Reusing the transition gate here would be wrong in a way nothing else notices:
  `was_hidden` names the nodes that were hidden *before* the change, so an
  ancestor un-hidden on this same pass is on it, and an inner wrapper shown
  beneath it would refuse its own restart. The gate also **takes away** what the
  node was already running, which the subtree walks cannot: a node *moved* into
  a hidden panel changes nobody's `display`, so the only thing that runs is its
  own re-cascade.
- **A subtree that stops being rendered loses its animations**, whole, whatever
  each box's own `display` computes to — `cancel_animations_in_subtree`, beside
  the transition cancel and under its own guard.
- **A subtree that starts being rendered again gets them back, from t=0** —
  `restart_animations_in_subtree`, at the same site that resets the scroll
  offset. This is the half that has no counterpart on the transition side, and
  it is not symmetry for its own sake: a node shown by an **ancestor** need not
  be re-cascaded at all. `set_style` drops the cached Stylo data of the node it
  was written to and of nothing else, so a panel un-hidden with
  `set_style("display", "block")` re-cascades the panel alone; without the walk
  its spinner would stop on the way in and never start again. A `class` write
  invalidates the subtree and so restarts descendants through the ordinary
  per-node path — the two routes differ, and the fixtures say which is which.
  The walk stops at any box whose own `display` is `none`, and skips the node it
  was called on, whose own cascade has already restarted it.

It costs O(subtree) on a change from `none` to rendered, which forces a full
layout and paint of that same subtree anyway; there is deliberately no "does
anything under here animate" guard, because there is no answer to that cheaper
than the walk. Measured on the worst case that can be built for it — hiding and
showing a 4000-node, animation-free panel, debug build — the walk costs **+4.2%**
of the cycle (21.06 → 21.95ms).

### `visibility: hidden` animates, and that is a frame clock nobody switches off

`visibility` is rendered here for exactly the reason it is rendered for a
transition: the box is generated, laid out and takes up space. It is also what a
browser does — a `visibility: hidden` element's animation runs in Chrome, it is
merely not painted.

The cost is worth stating plainly, because it is not the one-off a transition's
would be. An `animation: … infinite` has no duration to expire, so a rendered-
but-invisible spinner asks for a frame forever. That is now reachable through a
shipped component: #751 made the closed `Drawer`'s root `visibility: hidden`
precisely so its panel could transition, so a `Loader` placed inside a **closed**
drawer kept the app rendering until #912 paused it (below). Measured before
that, software backend, 804x600, closed drawer, 20 idle frames:

| closed-state spelling | `active_animations` | idle frames asking to redraw | ms per tick+paint |
|---|---|---|---|
| `display: none` | 0 | 0 / 20 | 0.001 |
| `visibility: hidden`, running (the `Drawer` before #912) | 1 | 20 / 20 | 2.53 |
| `visibility: hidden`, paused (the `Drawer` since #912) | 1 | 0 / 20 | — |
| open drawer, either spelling | 1 | 20 / 20 | 8.8 – 9.7 |

This is accepted rather than overlooked. Refusing an animation to a
`visibility: hidden` box would put desktop at odds with both the browser and the
transition rule next to it, for one component's benefit. The cure belongs to the
component — `animation-play-state: paused` on a closed overlay's subtree — and
since issue **#763** it works. A paused animation keeps its entry, because its
frozen sample still has to reach `computed_style` on each cascade, but it has
nothing to advance: `tick_animations` neither counts it nor marks its node dirty,
and `AboutToWait`'s "was there anything to tick" guard asks
`NodeTree::has_running_animations()` instead of whether `active_animations` is
empty. So a paused spinner schedules no frame, and resuming it continues from the
time it was paused at. A paused `font-size` (or any other text-measure) animation
is measured by **each cascade that writes its sample, and never per tick**.

That is the one cost this change adds, so it is stated with numbers: every
cascade of a node carrying a text-measure animation re-measures its text and
re-runs Taffy, whether or not the sample moved. Measured on 500 rows, release,
min of 20 (hover) / 12 (restyle):

| workload | no animation | with a paused `font-size` animation |
|---|---|---|
| one-row colour-only hover on that row | 0.143ms, 0 Taffy computes | 0.679ms, 1 compute |
| whole-document colour-only restyle | 16.1ms | 45.1ms (all 500 rows animated) |

It is bounded by how many nodes carry such an animation, which is rare, and the
behaviour it replaces paid a compute on *every frame* for the same node. The
narrowing is available and deliberately **not** done here: compare the node's
old `computed_style` against the post-animation style, rather than asking only
whether one of its animations has a `font-size` stop. That would make a hover
over an unchanged paused sample free.

The invalidation is also the **whole** of the guarantee, which is why issue
**#784** mattered: `compute_inline_block_layouts` measures an atomic inline out
of Taffy's cache, so text inside an `inline-block` was re-measured by nothing
when a `none` → rendered crossing changed it, and a paused sample stayed frozen
in the old font for good. `mark_atomic_inline_dirty` now marks those Taffy nodes
on an `ifc_dirty` pass instead of returning early.

A finished animation with `animation-fill-mode: forwards` or `both` is the same
shape (issue **#782**): its fill is as constant as a paused sample. The tick that
finishes it writes the fill and marks the node dirty — that frame shows the end —
and records it in `ActiveAnimation::settled`; later ticks re-apply it
without dirtying anything, and neither `tick_animations` nor
`has_running_animations()` counts it. A zero-duration infinite animation
(`0s infinite forwards`) is one of these: its active duration is `0 × ∞ = 0`, so
it finishes when its delay ends, as in Chrome (issue **#786**).

A finished animation **without** a forwards fill (`none`, `backwards`) has no
effect at all once its active duration ends, so the animated properties go back
to their cascaded values (issue **#783**). The tick cannot write those itself —
`computed_style` holds the last sample and nothing beneath it — so the tick that
finishes such an animation keeps the entry, settled, in
`Animations::finished_animations` — a map of its own, which no tick walks, so a
list of rows that each finished an entrance animation costs a running spinner's
frames nothing — and pushes its node onto `Animations::ended_animations`; `RinchDocument::tick_animations` restyles the node
(its originator, for a `::before`/`::after` box), and that cascade applies no
sample for it. The way back from the last sample is not a transition start: the
cascade drops those properties from its transition diff, because the
before-change style is the one updated to the current time. The kept entry is
what keeps it finished: a later class change, `animation-play-state: paused` or
theme toggle finds it by name instead of starting the still-declared animation
from t=0, as Chrome does. A new `animation-name`, or the element being rendered
again after `display: none` (#747), starts a new one; a restyle that gives it
more iterations runs it again, as with a fill (`start_animations` keeps
`settled` only while the animation has still ended; pausing it does not count
as un-ending it). One known gap: a real change of an animated property in the
same frame as the end starts no transition, because the diff drops that
property whole. Pinned by
`crates/rinch-dom/tests/it/animation_and_transition/finished_animation_no_fill_783_tests.rs`.

The fill is the value at the end of the active duration (`duration × count`):
iteration `floor(count)` at progress `fract(count)`, in that iteration's
direction, so `2.5 forwards` over `40px → 100px` holds 70px and
`1.25 alternate forwards` 85px; a whole count holds the end of its last
iteration and a count of 0 its start (issue **#785**,
`tests/it/animation_and_transition/fractional_iteration_fill_tests.rs`, Chrome 155's values).

The component library declares the pause itself (issue **#912**). `Drawer`'s
closed rule, and the closed states of `Popover`'s and `HoverCard`'s dropdowns —
the three overlays that close with `visibility: hidden` and take content —
pause every animation beneath them:

```css
.rinch-drawer__root--hidden * { animation-play-state: paused !important; }
.rinch-popover__dropdown:not(.rinch-popover--opened .rinch-popover__dropdown) * {
    animation-play-state: paused !important;
}
```

Every descendant, not a list of known spinners, because any component or app
rule can declare an animation. Not the pseudo-elements, although
`animation-play-state` does not inherit into them, so an `::after` spinner
under a closed overlay still runs — on rinch-web, and since #1004 on desktop
too, where a generated box carries its pseudo cascade and its animation starts
(#925; it keeps its clock across a cascade of its originator since #1023), keeping
the frame clock running. They are left out because rinch-dom matches
`::before`/`::after` rules with no ancestor bloom filter (#935), so `*::before`/`*::after` rules cost +10% of style instructions
on every page that loads the component CSS and +71% under a closed drawer.
`!important` because the `animation` shorthand
resets `animation-play-state` to `running`: without it the pause loses to any
shorthand of equal specificity declared later (`.rinch-loader__oval`) or higher
(an app's own `.panel .spinner`). An app that really wants an
animation to run inside a closed overlay needs an `!important` of its own. The
`:not()` is the exact complement of the rule that makes the dropdown visible.
A closed drawer holding a `Loader` therefore idles, and opening it resumes the
spinner where it stopped, as a browser keeps `currentTime`.

None of the three sites reads `transitions_enabled` (see "The page-load guard
arms transitions, and only transitions" above), and for the restart walk that is
a separate decision rather than a consequence. The walk shipped behind the flag,
and the flag is off for every cascade before the first layout completes — so a
panel shown by an inline `display` write on one of those passes dropped its
descendants' animations on the way out and did not start them again until
something unrelated re-cascaded the subtree. `animation_start_gating_tests.rs`
pins that shape twice, once for a spinner that never ran and once for one that
did, whose clock must restart inside the show pass.

The other flag-off pass, `recompute_all_styles_full`, reaches the walk too, and
an earlier revision of this page said it did not. A theme that un-hides a panel
runs the walk on the panel's cascade, **before** the descendants' own, so the
walk mints their entries from their pre-restyle `computed_style` — for an
`em`-sized spinner under a theme that also changes the font-size, stops on the
old basis (20px where Chrome gives 80px). Counting running animations cannot see
it, because every node is re-cascaded on that pass and the spinner runs either
way. What repairs it is the refresh above: each descendant's own cascade comes
after the walk and re-extracts the stops from its new style.

## Optimizations

Current and planned improvements to the rendering pipeline:

- **Dirty region caching** (software) - Only repaint the rectangular area covering changed nodes
- **Subtree pruning** (software) - Skip paint traversal for nodes outside the dirty region
- **Viewport culling** (both backends) - Skip nodes that fall outside the window. This is the
  dirty-region test against a second region that is always present, so it applies to a full
  repaint too. It matters most on the GPU: Vello discards invisible paths in its coarse stage,
  but only after flattening every one of them.
- **Clip elision** (both backends) - A clip layer that provably removes no drawn pixel is not
  pushed. Two cases qualify: a clip whose rect contains the whole render target (it can only
  remove pixels that are discarded anyway) and a clip nothing inside reaches past. Both require
  square corners — a rounded clip cuts the corners of its own box, so "nothing overflows" does
  not mean "nothing is cut".
- **Sensitivity flags** - Hover/active/focus only trigger repaints for nodes with matching CSS selectors
- **Batched redraws** - Multiple state changes are batched into a single repaint via the frame clock (`AboutToWait`, above)
- **Layer compositing** - GPU layers for transformed content (planned)
- **Text caching** - Glyph atlas for repeated text (planned)

Two things the first two do **not** do, because both would be visible bugs rather than
optimisations.

**Neither an ancestor's culling nor its elision can remove a `position: fixed` descendant.** A
fixed box is painted in viewport space, from the sequence of its nearest stacking-context
ancestor, so *that ancestor's* box says nothing about whether the fixed box is on screen — an
off-window stacking context holding one is therefore not pruned, and a clip whose subtree holds a
fixed box is never elided. Note the shape of that claim: it is about what an ancestor may
conclude, not about the fixed box itself. A fixed box is culled and elided on its own terms like
any other — one covering the window has its own clip elided, one 600px below the window is
culled — and both are correct, because in viewport space its own rect is the whole truth about
where it lands.

**How an ancestor knows: it measures the subtree, it does not read the node's category.** The
cull asks `layer_bounds::subtree_is_entirely_outside` — the same walk that sizes an opacity
layer — and prunes a stacking context only on a *definite* extent that misses the render target.
Every not-knowing means paint in full: a `position: fixed` descendant (which is what keeps the
paragraph above true, by construction), a `position: sticky` one (paint places it by an ancestor
walk the subtree does not contain), a `position: absolute` one that would escape a clip below its
containing block (#550), the walk's visit budget, and its depth cap.

The cull used to answer the syntactic question instead — decline for *every* stacking context
with children — and that was correct and expensive: an `opacity: 0.5` sheet parked below the fold
allocated, filled and composited a whole-surface pixmap every frame, 26.7ms against 0.8ms on
three of them at 1080x2460 (#562). Narrowing it to stacking contexts that *also* clip is the
obvious repair and is **wrong**: the skip-draw-and-recurse arm it hands the rest to runs before
any layer is pushed, so the sheet's fixed descendant came back unfaded, with the whole suite
green. Measuring the subtree is what makes the cheap answer and the correct answer the same one.

**And the cull tests a box's layout rect against the window grown by a margin**, not against the
window itself, because a `box-shadow`, an `outline` or a text run wider than its own box all put
ink outside the rect being tested.
