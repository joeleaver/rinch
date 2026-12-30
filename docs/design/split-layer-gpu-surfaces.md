# Split-layer GPU surfaces

**Status:** Decided (issue #1865). Joe accepted D1–D9 as recommended and chose
D10 (the oracle's tolerance) and its amendment, 2026-10-23.
Implementation follows the PR sequence at the end.
**Scope:** the desktop GPU window (`gpu` feature, Vello on wgpu). A
`RenderSurface` GPU frame and a GPU-path video. Software, web and the embed
API do not change, and `GameViewport` stays the base layer (#1866).

## Goal

#1768 part 3 (#1861) draws a GPU surface **in-scene**. Its texture is
registered with the window's Vello renderer and drawn as the element's
content, so it is clipped, rounded, faded, transformed, scrolled and
overlapped like any other block element. The cost is that every new surface
frame means a full Vello render: a 3–6 ms floor on the reference GPU, more
at 4K, and a partial frame barely helps.

This record designs an internal fast path that produces the same pixels at
roughly the cost of the old compositor layer. The app never chooses, and
there is no new API. The one decision point, `surface_route`, picks
**split** or **in-scene** per surface per frame. A pixel oracle pins
split == in-scene for every element behaviour.

## Summary of the design

The document paints into one window-sized **below** slice plus, for each
split surface, a small **above** slice the size of that surface's **region
R**. R is the content box's bounding box, snapped outward to whole device
pixels.

- **Below** is today's UI texture. It holds everything painted before the
  surface, and everything painted after it *outside R*.
- **Above** holds the content painted after the surface *inside R*, and
  nothing else. Usually nothing is painted there, so the slice does not
  exist.
- **The compositor** builds the frame in this order: below, then the
  surface's texture source-over within its clip chain, then above.

The issue sketched two window-sized slices that switch at the surface. The
region-sized above slice (D1) is what makes the empty case the common one:
a sidebar painted after a video in DOM order goes into below, not above.

```
paint order:   [ before the surface ] [ surface ] [ after the surface ]
                         |                 |          |            |
                         v                 |      outside R     inside R
                       below <-------------+--------- |            |
                                           |                       v
compositor:  below ──► surface (clip chain, source-over) ──► above (R only) ──► present
```

## Measured cost

These numbers come from the spike, extended for this record. The spike is
the local branch `spike-in-scene-gpu`, file
`crates/rinch/src/shell/spike_in_scene.rs`. Run it with
`cargo test -p rinch --features gpu --lib -- --ignored spike_ --nocapture --test-threads=1`,
through `heavy.sh`.

- **Hardware:** AMD Radeon 890M (RADV, Vulkan). The device has no timestamp
  queries, so each figure is wall time per frame including submit and wait,
  median of 120 frames.
- **Scene:** a static UI of 240 rounded cards. The surface changes every
  frame.
- **Rows:** A, B, C and V come from `spike_in_scene_cost`. S and M come from
  the new `spike_split_cost`. Both ran in the same session (2026-10-23).
- **Noise:** about ±0.3 ms between runs. Column A moved from 1.07 to 1.35 ms
  between two runs of the same case.

| ms, median | 1080p, 640×360 | 1080p, full | 4K, 640×360 | 4K, full |
|---|--:|--:|--:|--:|
| A: layer under the UI (old path) | 1.2–1.4 | 1.1 | 2.4–2.7 | 3.0 |
| B: in-scene, partial frame (#1861) | 3.3–3.6 | 8.4 | 3.5–6.1 | 14.5 |
| C: in-scene, full frame | 3.6–4.1 | 8.4 | 5.0–7.3 | 13.9 |
| **S1: split, above slice empty** | **1.19** | **1.05** | **2.68** | **3.11** |
| **S2: split, above slice cached** | **1.51** | **1.24** | **2.67** | **3.82** |
| S4: split, above slice re-rendered | 2.99 | 4.23 | 6.15 | 6.44 |
| S3: split, below (partial) and above re-rendered | 7.50 | 5.52 | 7.05 | 8.95 |
| M: Vello render of a clip mask, region-sized | 1.71 | 3.28 | 1.76 | 3.39 |

Video, 4K, full window, CPU frames: the layer path with upload (V1) took
5.5 ms; in-scene (V2) took 18.3 ms. A split video is V1's upload plus S1's
composite, so expect about 5.5–6 ms. That case was not measured on its own.

What the numbers say:

- **Surface-only frames** cost what the old layer did, with or without a
  cached above slice (S1, S2 against A). This is the case the issue is
  about: a game or video running under a static UI. Vello does not run at
  all.
- **A UI change inside R as well**, such as a ticking time label in a
  video's controls, costs S4, provided only the above slice re-renders.
  That needs per-slice damage (see *Damage per slice*). S4 is about equal to
  in-scene for a small panel and half of it or less for a full window.
- **S3** is the case where below also re-renders over R, and it is worse
  than in-scene for a small panel (7.5 against 3.5 ms): two Vello floors
  instead of one. Per-slice damage exists to keep a surface frame plus an
  above-only change out of S3. A frame that genuinely changes both (a
  scroll) pays S3. It pays it only on that frame, not on every surface frame.
- **The Vello floor scales with the target.** A region-sized render (M at
  640×360) costs about half of a full-window one. This is why the above
  slice and the mask are region-sized.
- **Caveat:** one iGPU, wall time, no GPU timestamps. Absolute values will
  differ on discrete GPUs. The ordering is what this record relies on.

## Memory

| | 640×360 | 1080p, full | 4K, full |
|---|--:|--:|--:|
| above slice (R × 4 bytes, Rgba8) | 0.9 MB | 8.3 MB | 33.2 MB |
| clip mask, when needed (R × 4 bytes; Vello renders to Rgba8 only) | 0.9 MB | 8.3 MB | 33.2 MB |
| composited target (window × 4 bytes, one per window) | — | 8.3 MB | 33.2 MB |

- **The composited target** already exists whenever a window has layers.
  The split path needs it whenever a surface is split.
- **The above slice's partial-frame target** shares the window's existing
  `partial_target` (#1718). That target only ever grows, up to the window.
- **Against in-scene,** a split surface leaves the Vello atlas. In-scene,
  the atlas holds a copy of each surface every frame. It is 8192² and capped
  at half that by `GPU_FRAME_ATLAS_BUDGET`, which is the "about six 4K
  surfaces" ceiling. A split surface costs its above slice and mask (zero,
  zero in the common case) instead of its atlas share.

## Painter split (rinch-dom)

The split happens where `paint_surface_frame` (`paint/surface_frames.rs`) draws the
frame today. That is after the element's background, border and outline,
and before its children. Everything already emitted is "before" and lands
in below unchanged, so the surface's own border and background stay in
below by construction.

### Trait

`Painter` gets one method with a default:

```rust
/// The surface `split` is drawn by the compositor, not in this scene. Every
/// op from here on is routed by region. Default: refused, the caller draws
/// the frame in-scene (software painter, wrappers that do not forward).
fn split_surface(&mut self, split: &SurfaceSplit) -> SplitVerdict { SplitVerdict::InScene(Refusal::Unsupported) }
```

- **`SurfaceSplit`** carries the surface id, the content rect, the fitted
  image rect, the element's inner radii and `node_transform`.
- **`SplitVerdict::Split`** means `paint_surface_frame` emits nothing for
  the frame. The clip for its own radius goes into the mask; see
  *Compositor*.
- **`SplitVerdict::InScene(reason)`** means it draws exactly what it draws
  today. The image is registered for every GPU surface, see *Risks* 1.
- **`ClipTrackingPainter`** forwards the call.
- **tiny-skia** keeps the default. Software paints in order already.

### The open stack

The Vello painter keeps a mirror of every open `push_clip`, `push_layer` and
`push_isolated_layer`: kind, fill, transform, shape, blend and opacity. It
keeps it only on frames that have a GPU surface, and a flag set before paint
says which frames those are. This is the same bookkeeping
`ClipTrackingPainter` already does for bounds (`CLIP_CULL`), widened to whole
ops so they can be replayed.

When the split happens:

1. **Check the stack.** A split is refused if any open entry is a group
   effect: a layer with opacity < 1, a blend other than `Normal`, or an
   isolated layer (masks, text-shadow groups). The verdict is
   `InScene(GroupEffect)`. Open clips, and `Normal` layers at opacity 1, are
   fine.
2. **Compute R.** R is `node_transform` applied to the content rect, then
   its bounding box snapped outward to device pixels. A transform that is
   not axis-aligned (a rotation or skew) is refused, `InScene(Transform)`;
   see D4.
3. **Build the clip chain.** It is the open clips plus the element's own
   inner-radius clip. If every one of them is a rectangle on whole device
   pixels, the chain is a scissor rect. Otherwise a small **mask scene** is
   recorded: the clips replayed and the image rect filled white, encoded
   where the window draws them (not moved to R's origin: see *As built*).
   See D2.
4. **Start routing.**
   - **Below:** push the inverse of R: the window rect with R cut out, filled
     **non-zero** with R wound the other way. Not even-odd: on lavapipe an
     even-odd clip nested inside another clip drops coverage it has (pixels
     left of R lost their after-content, about 24 levels off), where the
     backwards-wound non-zero path is right on lavapipe and RADV alike
     (*Risks* 2).
   - **Above:** two scenes for this surface, encoded where the window draws
     them.
     `above_in` holds what is painted while the clips open at the split
     are still open, **without** those clips (the compositor applies their
     coverage once, to the surface and `above_in` together, as the in-scene
     render does; see *Compositor*); `above_out` holds what is painted
     after they close. Content painted while only some of them have closed,
     with an antialiased ring still open over R, would need a third level:
     the painter taints the slice instead (D5's repaint), which is rare.

### Routing after the split

Every op after the split is routed by its device-space bounds, which
`ClipTrackingPainter` already computes for the cull:

- **Disjoint from R:** the op goes to below only.
- **Inside R:** the op goes to above only.
- **Straddling R:** the op goes to both. The inverse-R clip and the R clip
  keep each copy to its side.

### Pops past the split

A pop that closes an entry opened **before** the split would, in below, pop
the inverse-R clip instead, because that clip sits on top. So the painter
does three things in below:

1. pop inverse-R,
2. pop the entry,
3. push inverse-R again.

In the above scene, the same pop closes the replayed copy.

Because R lies on whole pixels, the coverage of inverse-R is exactly 0 or 1
(measured, *Risks* 2), and the ancestors' own clip layers are never split in
below. Below is the in-scene render outside R and the before-content inside
it, **bit for bit except one 8-bit level** on translucent or antialiased
after-content within one Vello tile (16 px) of R's edge: where a clip edge
runs through a tile, Vello sends that tile's content through its 8-bit blend
stack, one rounding more than in-scene. Snapping R to the tile grid does not
avoid it (an edge on a tile boundary still puts segments in the next tile).
D10 accepts that level.

### Anything after `paint_document`

The drag ghost, the inspect highlight and the `title` tooltip are appended
after `paint_document` (`build_gpu_frame`). They go through the same routing,
so a tooltip over a video lands in its above slice.

### Several surfaces

Each surface gets its own R and above scene. Below's inverse clip is the
window rect with every R cut out, each wound backwards, filled non-zero. A later surface whose R overlaps an
earlier split surface's R is refused, `InScene(Overlap)`: it is then simply
an image inside the earlier surface's above slice. See D7.

### Backdrop-reading content

There is one op in rinch that reads the backdrop it lands on:
`filter: grayscale()`'s `BlendMode::Saturation` overlay (the `has_filter` branch of
`paint_node_unmasked` in `paint/mod.rs`). Text-shadow's `Plus` layers sit inside an isolated layer, and
the brightness overlay is source-over, so neither reads the backdrop.

In an above slice, a Saturation overlay would desaturate a backdrop with no
surface in it. So an above slice that receives one is **tainted**, and that
frame is painted again with the surface in-scene. See D5.

## Compositor

`shell/split_compositor.rs` (`SplitCompositor`, PR 1). GameViewport base
layers (#1866) still come first, unchanged.

One render pass over the composited target, with **no blend state**: every
blend is done in the shader, in f32, from texel loads, and each pixel is
written once (below is drawn in scissored strips around the regions).

1. **`fs_below`**, the target outside every R: below, premultiplied.
2. **`fs_surface`**, scissored to R, once per split surface (they overlap
   nothing, D7). For each pixel, with `∘` premultiplied source-over:
   ```text
   X   = above_in ∘ (surface · own ∘ below)
   Y   = mix(below, X, ancestors)
   out = above_out ∘ Y
   ```
   - **Source-over onto below**, so a transparent texel shows the element's
     own background, exactly as in-scene.
   - **The sample is Vello's.** The shader repeats `fine.wgsl`'s image arm
     (medium quality): the image-to-device transform as Vello encodes it
     (the fill's transform times `centre_sampling`'s brush transform, cast
     to f32), its inverse as `transform_inverse` computes it, the pixel's
     top-left corner mapped, the clamp, the bilinear quad and `mix` in the
     same order, then `rgba · (1 − fg.a) + fg`. At 1:1 on whole pixels this
     is bit-exact; resampled, it can land on the other side of a rounding
     tie (D10 amendment).
   - **Straight alpha** textures are premultiplied per texel, as Vello's
     `maybe_premul_alpha` does.
   - **Two coverages.** `own` is the surface's own: its image rect under its
     inner radius and `object-fit` clip. `ancestors` is the clips open
     around it. Each is a `Coverage::Rect` (every edge a whole-pixel rect
     edge; 1 inside, 0 outside) or a `Coverage::Mask`, an R-sized texture
     Vello renders (the clips replayed, a rect filled white). A mask is
     re-rendered only when its inputs change: scroll, resize, a radius
     transition, frames that re-render below anyway.
   - **The ancestors' coverage is applied once**, to the surface and
     `above_in` together, because in the scene they share the ancestors'
     clip layer. Applying it to each separately (the first version of PR 1)
     conflates on an antialiased ring: with a control bar over a video in a
     rounded card, pixels on the ring inside R were up to 66 levels off
     (#1887 review). Applied once, the only error left on the ring is D8's
     bound as restated: `c(1 − c)(1 − k) · |I − O|`.
   - **Opacity:** none. A surface inside an opacity group is refused (D3a).
   - **Transform:** any affine in the shader; the painter refuses anything
     but translate and axis-aligned scale (D4a).
3. **Present:** `present_step` as today. `presented_texture` (#1799) must
   treat a split frame as layered, so a screenshot reads the composited
   texture.

Why in the shader rather than with blend states: the hardware blend unit
need not compute in f32, and a chain of blends rounds between steps; one
shader expression rounds once, as Vello does.

Measured (`split_composite_cost_probe`, release, Radeon 890M, wall time,
median / p90 of 120, the UI unchanged so no Vello), against the old layer
path (`blit_layer_view` + `overlay_ui` + the present copy):

| ms | 1080p, 640×360 | 1080p, full | 4K, 640×360 | 4K, full |
|---|--:|--:|--:|--:|
| old layer path | 0.46 / 0.55 | 0.54 / 0.76 | 1.36 / 1.63 | 1.67 / 1.90 |
| split, above empty | 0.47 / 0.73 | 0.58 / 0.80 | 1.32 / 1.49 | 1.76 / 2.06 |
| split, above cached | 0.52 / 0.77 | 0.65 / 0.89 | 1.39 / 1.61 | 1.80 / 2.07 |

(Before below skipped the regions, full-window 4K was 2.00 / 2.21 ms: the
region was written twice.)

### Border, padding and background

All three are before-content, so they are in below. R covers only the
content box, so after-content that overlaps the border (a negative
`outline-offset` on a later element, for instance) is outside R and stays in
below, in order.

The surface's own outline is painted before the frame. That holds in-scene
and in split alike, so it needs no special case.

## Damage per slice

- **A new surface frame alone** marks nothing paint-dirty. That is a change
  from #1861, where it marks the surface node. The frame is a recomposite
  from the cached slices (S1 or S2). `build_gpu_frame` returns
  `GpuFrame::Unchanged` for the scene, and the runtime still composites and
  presents.
- **UI damage** comes from the paint-dirty nodes. Each damaged node is
  placed by paint order:
  - A node before the surface, or after it with ink outside R, damages
    below.
  - A node after the surface with ink inside R damages the above slice.
  - A rect that cannot be attributed (a removed node's old rect, for
    instance) damages every slice it intersects. That is conservative.
- **Re-rendering a slice** works like `render_partial` (#1718). Below uses
  the existing path. Above renders its scene into the shared partial target
  and copies the damaged rects into its texture. (As built, PR 3 replaces a
  touched region's slices whole instead; see below.)
- **An empty above slice** is one into which the last full paint routed no
  draw op, with no partial frame adding one since. Its texture is dropped.
  A partial frame cannot prove that something which left the slice made it
  empty, so the texture stays until the next full paint. That is correct,
  only a little memory late.
- **R moving or resizing** (scroll, layout) damages old R ∪ new R in below.
  It re-renders the above slice in full, and the mask if there is one. Slice
  textures grow in `PARTIAL_TARGET_STEP` steps, so a 1-pixel resize does not
  reallocate.

### As built (PR 3)

PR 3 implements the coarser half of the above, and leaves per-slice damage
inside a region for a later PR:

- **A surface-only frame** is as designed: the runtime does not mark a
  surface it composites split as damage, `build_gpu_frame` paints nothing,
  and the window composites from the kept slices.
- **Damage that meets a kept region** has the whole region added to it
  (`RinchApp::build_gpu_frame_split`). Every node over the region is painted
  again, the surface is split again, and its slices are replaced whole; below
  is re-rendered over the damage as any partial frame (S3, not S4). Damage
  elsewhere leaves the kept slices alone.
- **A slice is only made from a frame that painted all of its region**
  (#1899 review). A partial frame culls what lies over R outside its damage,
  while the surface node itself is painted, and split, whenever its **ink**
  rect (padding, border, shadow, outline) meets the damage: a slice made
  then lacks what is over it. So the damage meeting kept regions grows to a
  fixpoint (adding one region can merge the damage into a rect that meets
  another), and after the paint every split whose region the damage does
  not cover has its region added and the frame painted again. That second
  paint is a safety net, not the path: the damage also meets a kept surface's
  element ink up front (its shadow, border, padding: `SurfaceSlice::ink`, what
  the paint cull tests), and a region whose ink it meets is added before the
  first paint (#1899 second review: a caret blinking in a surface's shadow
  painted every blink twice). The tests count passes (`split_paint_passes`).
- **R and routing bounds grow one pixel left only for a fractional left
  edge** (the box's, or the fitted frame's in R's first column). The #1894
  review's 9-level case at a whole-pixel edge came out exact on the GPU
  without any growth (#1899 second review), and a growth at whole pixels
  made two surfaces touching side by side overlap: the second was refused
  and every frame became a partial repaint.
- **A full frame** replaces every kept slice.
- **Slices are rendered where the window draws them.** The painter encodes
  above slices and masks in window coordinates; the window renders each into
  a scratch target reaching R's far corner and keeps R (`split_frame/render.rs`). A
  slice rendered moved to R's origin flipped an MSAA sample on an own-radius
  corner (16 levels), the runtime oracle's first finding, as #1718 found for
  partial frames. Cropping to R's 16-px tiles instead (moving the scene by
  whole tiles) was measured (`split_slice_shift_probe`): exact below 1024 px,
  but at a 4K window's far side one or two pixels differ by up to 24 levels,
  by whole tiles and by 31 px alike: f32 magnitude, not tile phase. So the
  scratch target stays; one is shared by all of a window's slices, grows in
  128-px steps and is freed when nothing is split. Its cost is the D6 note.
- **The inverse clip's outer edge lies outside the window**: an edge on the
  window's own edge sent every tile along it through Vello's 8-bit blend
  stack (one level off on a shadow at the window's bottom, far from any
  region; the #1899 review's random sequences).
- **Slicing only on a frame with a GPU frame to split** (no mirror of the
  open clips otherwise), and a split surface whose texture changed size
  under its slice (the atlas share moved) is damage.
- **Taint (D5a)** repaints the frame with every surface in the scene, and
  splitting stays off for 120 frames before it is tried again. The record's
  "until the style or structure generation changes" has nothing to key on:
  rinch has no such generation.
- **A `GameViewport` is split as a base slice** since #1866 (*As built
  (#1866)* below). Only while its split is refused does a `GameViewport`
  layer go under the UI, and then the window does not split that frame (and
  the surfaces it had split are repainted into the scene).
- **The memory cap (D6) as built (PR 5).** Counted: the scratch target at
  the size the kept slices need (it is dropped when larger) and each kept
  slice's coverage masks and above slices (R-sized each). Not counted: the
  window's own textures, a `RenderSurface`'s texture (the app's), and, since
  D6's second amendment, the CPU frames uploaded for split video (still
  allocated and freed as before; `split_frame::cost::COUNT_UPLOADS`). With the
  uploads counted, as first built, D6b's
  twice-the-window refused a full-window video under its controls at any
  size (scratch rounded up to 128 px, `above_in` and the frame: 25.4 MB at
  1080p against 16.6, 99.8 MB at 4K against 66, about 3.06 windows), so the
  cap is **4 windows** (`SPLIT_MEMORY_CAP_WINDOWS`; 33 MB at 1080p, 133 MB at
  4K). It is applied after paint, from the slices as built, not before
  paint in `surface_route`: whether a slice has above slices or masks is
  known only once the frame is painted. The frame's slices are added in paint
  order to what stays split from earlier frames; the first that passes the
  cap and every one after it are named to the painter
  (`VelloPainter::refuse_split`, `Refusal::MemoryCap`) and the frame is
  painted again, as for taint. They stay refused until the cap grows (a
  resize that does not grow it keeps them: a resize storm otherwise painted
  every frame twice, #1911 review), a split surface the cap did not refuse
  goes, or 120 painted frames pass. A painter that splits what it was told to
  refuse sends every surface to the scene, logs an error once and suspends
  splitting as taint does.

### As built (S4)

A partial frame whose every change inside a kept region R was painted
**after** its surface leaves below as it was over R: the change went to R's
above slices, and below is cut out around R. Only the above slices (and
masks) are rendered again; below's render and copy skip R
(`RinchApp::gpu_frame_kind`, counter `split_below_kept`). A badge or a label
over a video changing renders no below at all.

- **Attribution.** On a frame with something kept split,
  `compute_damage_attributed` returns each change's rects with the node
  whose paint draws them (`NodeDamage`): the node itself, a text node's IFC
  root, a box-less inline's root. `None`, never placed after a surface, for
  a removed node's old rect, a reordered box, a node drawn by an owner, a
  split inline's fragments, a box-less wrapper's subtree, and **any** change
  to a box that is no stacking context and has a positioned descendant with
  a negative `z-index` under it (no stacking context between): that
  descendant is hoisted into an ancestor's negative layer and paints before
  the box starts, and a change to the box (its clip, its scroll offset, its
  position) can change it (#1923 review: a clip or scroll change left 57
  pixels inside R stale, up to 40 levels off). The walk that finds such a
  descendant (`hoists_negative_z`) stops at stacking contexts and answers
  "not placed" past 256 nodes, counted on `split_hoist_walk_nodes`. A frame
  marked dirty without naming what changed attributes nothing. A removal
  restyles the whole document today, so its frame is full; the removed-rect
  entry is for the day it is not.
- **Placement in paint order.** The nodes whose changes meet a kept region
  are watched (`set_paint_order_watch`); paint reports when it starts each
  (`Painter::note_node_start`, through `ClipTrackingPainter`), and
  `VelloPainter::node_starts` records how many surfaces were split by then.
  A change is above-only for the `i`th split when its node's first start
  came after it (the count only grows through a paint, so every later start
  does too).
- **Below kept** for a kept surface split again when every change meeting
  its region is above-only. (A surface whose region moved was moved by its
  own node or an ancestor, painted before its split, so that change is not
  above-only: no separate check of the region is needed.) The partial frame's rects then exclude R,
  and its target shrinks to what is left; with nothing left the frame is
  `Unchanged` for the UI texture.
- **Conservative everywhere else**: a node not started (hidden, culled), a
  surface that moved or was not split again, an unattributed change. All of
  these re-render below as in PR 3.
- **Oracle**: `gpu_split_runtime_above_only_changes` (controls across R and
  a badge inside it recoloured or moved, a label's text: below kept; the
  box under the surface, a box later in the tree painted first by a lower
  `z-index`, a badge hidden: below re-rendered), every case against
  in-scene pixels with `split_below_kept` pinned. Treating every region as
  above-only fails the under-box and lower-z cases (a hidden badge's old pixels were in the above slice, which is replaced, so keeping below there is right).

## The decision point

`surface_route` (`render_surface/frames.rs`) stays the only place that routes a
surface. Its GPU arm grows a placement:

```rust
pub(crate) enum SurfaceRoute {
    Pixels,
    GpuImage { device: &'static GpuHandle, placement: Placement },
}
pub(crate) enum Placement { Split, InScene(Refusal) }
pub(crate) enum Refusal { Unsupported, GroupEffect, Transform, Overlap, Tainted, MemoryCap, ... }
```

Before paint, `surface_route` decides from what it knows:

- whether the host can split (the desktop GPU window can; an embed context
  takes `Pixels` as today),
- the memory cap (D6),
- the painter's verdict for this surface on the last frame.

That last input is what sizes the target. A surface refused last frame is
sized for the atlas (`gpu_atlas_scale`). One planned for a split is sized at
full resolution, since it uses no atlas.

The painter's verdict at the split itself is final for the current frame.
For every refusal except `Tainted`, the frame is drawn in-scene on the spot,
and the verdict is recorded for the next `surface_route`.

Debug builds log one line each time a surface's placement changes, for
example `rinch: render surface 3 drawn in-scene: inside an opacity group
(div.card)`. Release builds do not log.

A route change cannot flicker, because in-scene and split produce the same
pixels (the oracle). A video fading in through `opacity` is in-scene for the
fade and split afterwards.

## Fallback to in-scene

| Reason | Detected | Why |
|---|---|---|
| Group effect on the surface or an ancestor: opacity < 1, non-Normal blend, mask, isolated layer | at the split, from the open stack | a group composites as one; it cannot be cut into slices (D3) |
| Transform not axis-aligned | at the split | the compositor maps rects only (D4) |
| R overlaps an earlier split surface's R | at the split | one above slice per surface (D7) |
| Backdrop-reading op in an above slice (grayscale's Saturation overlay) | while routing | the backdrop of the above slice has no surface in it (D5) |
| Slice memory over the cap | `surface_route`, before paint | D6 |
| Host cannot split (embed context, software) | `surface_route` | unchanged from #1861 |

Not on this list, because they split exactly:

- a z-index sibling above or below,
- a scroll clip on whole pixels,
- the surface's own `border-radius`, border and padding,
- `filter: brightness()` on an ancestor (its overlay is source-over
  after-content),
- text-shadow above the surface,
- scrollbars over it.

## Video, and later GameViewport

- **Video** takes the same route. Its frames are CPU pixels, so the split
  uploads them with `FrameUploader` into a texture and blits it with
  `blit_surface`. That is the old V1 path plus the clip chain, about
  5.5–6 ms for full-window 4K against 18.3 in-scene. In-scene fallback stays
  as #1861 has it: a new `ImageData` per frame.
- **`GameViewport`** is not on this path. It stays the base layer (#1866):
  drawn under the whole UI, with rinch adding one blend per game frame.
  #1866 changes the viewport paint code and the base-layer ordering in
  parallel. This design assumes base layers come first in the composite,
  below's overlay second, and split surfaces after that. That ordering must
  be re-checked against #1866's PR when it lands. There was no PR when this
  record was written.
- **Video as built (PR 4).** The runtime hands paint the split-able video
  viewports by name (`rinch_dom::paint::set_viewport_split_ids`, name to
  surface id); the video arm of paint offers the frame to `split_surface`
  after its black letterbox backdrop, which stays in the scene beneath it
  (`straight_alpha`, as `draw_image` draws a CPU frame; the viewport's
  `border-radius` as the own clip; fitted `contain`, which both paths
  hard-code whatever the element's `object-fit` says, #1908).
  `SplitFrame::upload_split_frames` uploads each new frame into a texture per
  id, after paint and only for the videos the frame keeps split (the #1906
  review: uploading before paint uploaded a hidden, culled, refused or
  overlapped video's frames too, 0.9 ms a frame at 1080p, and a hidden one
  held its texture; `split_frame_uploads` counts them). A new frame of a
  video the window composites split is not damage unless its size is not the
  slice's (`prepare_split_viewports`, shared by the runtime and the oracle;
  the #1906 review: a size change mid-stream, as adaptive streaming makes,
  was composited with the old slice's transform on every later frame):
  a playing video under a static UI is an upload and a composite, with no
  Vello. Measured (release, RADV, median): 4K full-window, 4.85 to 6.52 ms
  between runs; 1080p 1.64 ms. An opacity on the viewport is a group effect: in the scene (D3a).
- **`GpuTextureRegistrar`** is unchanged.

**How `GameViewport` fits on the split path (after PR 3; #1866 is parked
behind #1865).** #1866's second review found that clearing the UI around a
viewport by closing, erasing and reopening Vello's clips leaves a halo of up
to 64/255 along every closed clip, and breaks partial-equals-full. On the
split path the viewport is a surface like the others with one difference:
it is a **base** layer: inside its coverage the game *replaces* what was
painted before it (the UI behind it is cleared through), instead of going
over it. The painter's split, at the viewport's place in paint order,
records its region and its coverage (own and ancestors') exactly as for a
surface, and the compositor's formula changes in one term:

```text
X   = above_in ∘ (game · own + below · (1 − own))      (a surface: game · own ∘ below)
Y   = mix(below, X, ancestors)
out = above_out ∘ Y
```

Nothing in below's encoding changes (no clip is closed or reopened), and the
oracle is the same one, with the in-scene reference painting the viewport's
box transparent. It is a `SurfaceDraw` with a `base: bool`; PR 3's
`SplitFrame` and `SplitCompositor` are where it goes; until then a window with a `GameViewport` layer does not split.

**As built (#1866, PR #1883).**

- **Two coverages, not one.** A letterboxed frame covers less than the box,
  so `own` stays the image's coverage (as for a surface) and a base slice
  adds a `clear`, the box under its own radius (`BaseSlice`, `BaseDraw`):
  `X = above_in ∘ (game · own ∘ black · clear + below · (1 − clear))`, where
  `black` (opaque black under the image inside the clear) is set for a CPU
  frame, fitted `contain`, which keeps the layered path's black bars (#354).
  A GPU texture is stretched over the box (`fill`), as the layer was, so
  there `own` is the clear. Texels are composited as they are (the layer
  path's premultiplied reading).
- **Paint** offers the viewport where it used to erase it, after its own
  background and inset shadow (`offer_base_split`); taken, nothing is
  cleared in the scene. The runtime names the viewports it may split
  (`set_base_viewports`) and holds no layers then: the UI is rendered over the
  window's base.
- **A refused base split** (D3a, D4a, D7a, D6, D5a: the same refusals as a
  surface's) is reported (`take_base_refused`), and the runtime paints the
  frame again with nothing split and the games as layers under the UI, with
  an in-scene `DestinationOut` erase (no clip closed or reopened), for
  as long as the reason lasts (R1; 120 frames at a time until #3929). That
  erase left a
  band of a clipping ancestor's background along the clip's edges near the
  viewport until #3927, which also erases beneath each clip; the group and
  transform cases warn already.
- **The embed overlay** splits too (Joe, 2026-10-27): `RinchOverlayRenderer::render`
  takes `&mut RinchContext` (it took `ctx.scene()`), paints with every
  viewport a base with no game (`set_bases_without_game`), and composites with
  `composite_straight`, so its texture stays straight alpha. `RinchContext::scene()`
  keeps the in-scene erase, for hosts with their own Vello. The split modules
  moved from `shell` to the crate root so the `embed` build has them.
  The slices are the renderer's and the scene the context's, so since #1976
  each sliced frame is stamped and a renderer holding another stamp (a new
  renderer after a device loss, or another renderer's or context's turn) has
  the frame painted again.
- **The order** this record assumed (base layers first, below second, split
  surfaces after) is now one pass: a base is a slice like the others, and two
  regions never overlap (D7).

## Oracle

**The rule:** for each case, render the same document twice through the real
runtime path, with the placement forced to `InScene` and then to `Split`.
Read back the presented texture and compare.

D10 sets the rule. Each tolerance applies only to the pixels it names, which
the test computes from the case's geometry; **every other pixel must be
bit-equal**, so a regression cannot hide inside a blanket tolerance.

| Pixel class | Allowed difference |
|---|---|
| Every pixel not in a row below | **bit-equal** |
| Translucent or antialiased after-content over the surface (inside R), in either above slice | ≤ 1/255 per channel (the above slices are stored in 8 bits, then blended) |
| Translucent or antialiased after-content outside R, within one 16-px tile of R's edge | ≤ 1/255 (Vello's blend stack in tiles the inverse clip's edge crosses) |
| Fractional coverage of the surface's own clip chain (mask) | ≤ 1/255 (one extra 8-bit rounding) |
| Translucent surface pixels (texel alpha × coverage strictly between 0 and 1) | ≤ 1/255 (D10 amendment: the surface blended over below in a different float order from Vello's) |
| Every pixel a **resampled** surface covers (scaled, or at a fractional offset) | ≤ 1/255 (D10 amendment: rounding ties broken by float order) |
| An ancestor clip's antialiased edge outside R, within one tile of it | ≤ 1/255 (D10 amendment: the ancestor's layer through the 8-bit blend stack) |
| Transparent window, inside R or within one tile of it, pixel with alpha < 255 | ≤ 1/255 (inside R below is read back from 8 bits of straight alpha and blended again; near R the inverse clip's blend stack holds below's translucent backdrop in 8 bits; elsewhere the compositor's premultiplication is the present pass's, exact) |
| AA ring of an **ancestor** clip that crosses R | D8's bound as restated, c(1 − c)(1 − k)·\|I − O\| in premultiplied RGBA, plus one level |

### Cases

Each case is an element behaviour from the issue's list and from the #1861
docs:

- own `border-radius`, border, padding and `object-fit: contain`
  letterboxing;
- an ancestor clip on whole pixels (scrolled half out);
- an ancestor rounded clip, with and without a background on the clipping
  ancestor;
- opacity on the element and on an ancestor (a fallback, so equal by
  construction; the test pins that the fallback happened);
- a z-index sibling above and below;
- a positioned overlay straddling R (controls bar), and one disjoint from R
  but later in DOM order (the sidebar case: the above slice must be empty);
- a translate-and-scale transform, and a rotation (fallback);
- two disjoint surfaces, and two overlapping ones (fallback);
- an alpha surface with straight and with premultiplied alpha;
- a partial frame with damage inside R only, with damage outside R only, and
  with a scroll;
- a tooltip over the surface;
- grayscale over the surface (taint, then a repaint);
- a transparent window.

### Positive controls

Positive controls are built with the oracle, not afterwards. An oracle that
never fails proves nothing:

- a split composite with the above pass skipped must fail the overlay case;
- a split that blits with `Replace` instead of over must fail the alpha
  case;
- a below slice without the inverse-R clip must fail the straddling case;
- a coverage rect one pixel short, and an alpha type swapped;
- the ancestors' coverage applied to the surface and `above_in` separately
  must fail the rounded-card controls case.

All in `gpu_split_controls_the_oracle_sees_each_fault`. PR 1 was also run
against mutants of the compositor's shader (the #1887 review's 35, and eight
on the reworked shader); every one is killed except four that are
equivalent or within D10: `m05` (fraction taken from the clamped uv: equal
wherever the image is not sampled past its edge, which the clamp makes
equal), `m27` (`mix` operand order), `m29` (the matrix transposed: equal for
the axis-aligned transforms D4a admits) and `m35` (the sample rounded to 8
bits: within the resampling class).

### Where the oracle runs

The GPU half is `#[ignore]`d like `gpu_partial_frame_1718_tests`, since CI
has no adapter. The CPU half runs in CI: the painter's routing (op counts per
slice, balanced pushes per scene, each refusal reason) needs no GPU. D9 asks
whether to give CI a software Vulkan for the GPU half.

## Decisions

All nine were accepted as recommended (Joe, 2026-10-23).

### D1. Slice shape

- **a.** Two window-sized slices per surface, switching at the surface, as
  in the issue sketch. Above holds everything painted after the surface,
  anywhere. A sidebar or footer after the surface in DOM order makes it
  non-empty, so the common case is not empty. It also costs 8.3 or 33 MB
  per surface.
- **b.** Below is window-sized and holds the after-content outside R. Above
  is R-sized and holds only what is painted over the surface.
  *(recommended)* Above is empty unless something really overlaps the
  surface, and it costs R × 4 bytes. The price is the inverse-R clip and
  the re-push on pops.

### D2. Clip chain for the surface blit

- **a.** Analytic rounded rects in the shader, up to N, with a fallback
  beyond. No extra render, but the antialiasing is not Vello's, so curved
  edges differ by up to a coverage step from in-scene and the oracle cannot
  be tight there.
- **b.** A Vello-rendered mask for any chain. Exact (±1), but a region-sized
  render (M: 1.7–3.4 ms) each time the chain moves.
- **c.** A scissor rect when every clip is a whole-pixel rectangle, which is
  free and exact. Otherwise a Vello mask, re-rendered only when the chain
  changes. *(recommended)* The common cases are a plain rect or a scroller.
  The mask's cost lands on frames that re-render below anyway.

### D3. A group effect wrapping the surface (opacity, mask, blend)

- **a.** Fall back to in-scene for any group on the surface or an ancestor.
  *(recommended for the first ship)* A fade costs in-scene for its
  duration, with no visible switch.
- **b.** As a, but compositor opacity when the group holds only the
  element's own box and the surface is opaque. In that case the result is
  exactly α·frame + (1−α)·backdrop inside the content box. This needs an
  "opaque" flag on surfaces, which GPU textures do not have today.
- **c.** Nested group slices: the group gets its own below, surface and
  above, is composited into a group texture, then blended with its opacity
  or mask. This is general, and it is a compositing tree. A follow-up issue
  if fades over video matter.

### D4. Transforms

- **a.** Translate and axis-aligned scale in the compositor. Rotation and
  skew fall back. *(recommended)* `all_surface_layout_rects` already works
  in axis scales.
- **b.** A full affine in the compositor: a transformed quad, the mask in
  local space, and R as the transformed bounding box. More shader and more
  oracle cases, for rotated videos.

### D5. Backdrop-reading content found over the surface while painting

- **a.** Paint the frame again with that surface in-scene, and keep it
  in-scene until the document's style or structure generation changes.
  *(recommended)* It costs one extra CPU paint on the frame where it appears,
  and it is rare (only grayscale over a surface).
- **b.** A pre-paint scan of every node painted after the surface whose box
  meets R, looking for `filter: grayscale`. No repaint, but a walk on every
  frame that has a surface.

### D6. Memory cap for split slices (above slices and masks; the composited target not counted)

*As built, the window also holds one **scratch target** for rendering slices
in place (see Damage per slice, As built): up to R's far corner, so up to the
window's size (33 MB at 4K) while anything is split, and none otherwise. The
cap PR counts it.*

- **a.** A fixed 64 MB per window.
- **b.** Twice the window's own texture bytes: 16.6 MB at 1080p, 66 MB at
  4K. This scales with the display, the way the slices do. *(recommended)*
- **c.** No cap.

  Over the cap, surfaces are split in paint order until the next one does
  not fit. The rest fall back with `MemoryCap`, then use the atlas with its
  own never-silent budget (#1861).

**Amendment (decided, Joe, 2026-10-25).** The cap counts all four: the
scratch target, the above slices, the coverage masks and the uploaded video
frames. It is **4×** the window's texture bytes (`SPLIT_MEMORY_CAP_WINDOWS`),
not D6b's 2×. Building the cap (PR 5) showed that with everything counted, 2×
refused the commonest case, a full-window video under its controls:

| Held while split | 1080p | 4K |
|---|---|---|
| scratch target, rounded up to 128 px | 8.85 MB | 33.4 MB |
| `above_in`, the size of R | 8.29 MB | 33.2 MB |
| the uploaded frame, at window resolution | 8.29 MB | 33.2 MB |
| **total** (about 3.06 windows) | **25.4 MB** | **99.8 MB** |
| D6b's cap (2 windows) | 16.6 MB | 66.4 MB |
| the cap (4 windows) | 33.2 MB | 132.7 MB |

Even without the upload it was 2.07 windows, over 2× because of the scratch
target's rounding. The upload is not extra memory against in-scene, where
the same frame sits in Vello's image atlas, but it is counted all the same.
A 640×360 video in a page holds about 3.4 MB.

**Second amendment (decided, Joe, 2026-10-25).** The uploaded video frames
are **not** counted: the cap counts only what splitting adds over drawing
in the scene, the scratch target, the above slices and the masks. In the
scene the same frame sits in Vello's image atlas, so counting the upload
charged the split path for memory the scene holds anyway, and at 1080p the
cap equals exactly one 4K frame: a 4K stream in a 1080p window could never
split under its controls (#1911 review). The multiple stays 4×. A
full-window video under its controls now holds about 2.07 windows (17.1 MB
at 1080p, 66.6 MB at 4K), a 4K frame in a 1080p window among them. The
frames are still uploaded, held and freed exactly as before.

### D7. Two split surfaces whose regions overlap

- **a.** The later one in paint order falls back. It is then an image inside
  the earlier one's above slice. *(recommended)*
- **b.** Both fall back.

### D8. Ancestor clips with antialiased edges crossing R

An example is a rounded `overflow: hidden` card with a video filling it. On
that 1-pixel ring the clip's coverage c is applied to below, the surface and
above separately, rather than once to their composite (conflation). The
error is c(1−c) × (the clipping ancestor's background − what is behind the
ancestor), at most a quarter of that difference, on the ring only. It is
**zero when the clipping ancestor has no background**, or when its
background matches what is behind it. Browsers that composite a video in a
rounded clipping parent have the same artifact.

- **a.** Accept it. The oracle pins the bound on ring pixels, and bit
  equality where the ancestor has no background. *(recommended)*

**Restated 2026-10-25 (a wording correction, not a new decision; same form,
same size).** The #1887 re-review derived the error independently and found
the "zero" condition above backwards: rinch-dom paints an element's
background *before* it opens its overflow clip, so a card's own background
lies **behind** the clip, with the page. The bound, in premultiplied RGBA:

```text
c(1 − c) · (1 − k) · |I − O|
```

- `I`: everything painted inside the ancestors' clips beneath the surface
  (between nested clips included), composited over `O`;
- `O`: what lies behind the clips (a card's own background among it);
- `k = (1 − s)(1 − a)`: how much of what is beneath the surface shows
  through the surface (`s`, its alpha times its own coverage) and `above_in`
  (`a`).

It is zero when nothing is painted inside the clips beneath the surface, so
the common card, background and all, is exact (the re-review measured 0
pixels); a card holding the page inside its clip, with no background of its
own, is the nonzero case. The compositor applies the ancestors' coverage
once, which is what makes the error this and no larger.
- **b.** Fall back whenever such a ring crosses R. Exact, but it sends
  "video in a rounded card" to in-scene, one of the most common layouts.

### D9. Running the GPU oracle in CI

- **a.** Leave it `#[ignore]`d. Run it locally on a GPU before a batch, as
  #1718's are.
- **b.** Add a lavapipe (Mesa software Vulkan) job for the `gpu` oracle
  tests on `batch/` PRs. It costs CI minutes and a new job to keep green.
  The upside is that a split regression cannot land silently.
  *(recommended)*

### D10. The oracle's tolerance (decided after PR 1's measurements)

PR 1's measurements (*Risks* 2) showed that "pixel for pixel" cannot hold
for translucent or antialiased content painted after the surface near or over
it: slicing adds one 8-bit rounding there, on RADV in the below slice and on
every adapter in the above slice.

- **A.** Bit-equal everywhere except up to 1/255 per channel on translucent
  or antialiased after-content over the surface or within one Vello tile of
  R's edge; the mask edges keep their one level, and D8 its bound.
  **(chosen, Joe, 2026-10-23)**
- **B.** Split only when nothing painted after the surface reaches R or its
  tile neighbourhood, and stay bit-exact. A video with visible controls, a
  tooltip or a caption over it would lose the speed-up.

**Amendment (decided, Joe, 2026-10-23).** Building the compositor showed
three more places where slicing adds one rounding, each at most one level,
each now a class of its own in the oracle (`D10_AMENDMENT` in
`shell/split_compositor_1865_tests.rs`, which also lists the cases that need
it):

1. **Translucent surface pixels** (texel alpha × clip coverage strictly
   between 0 and 1), whatever is beneath them. Where the content beneath is
   itself translucent or antialiased, in-scene keeps it in float and below
   stores it in 8 bits; over opaque content too, the blend lands on rounding
   ties that the two shaders break differently (the #1887 review measured
   96 one-level pixels over opaque slate). *Wording corrected 2026-10-23:
   it first read as conditional on translucent content beneath; the class
   the oracle allows was always the unconditional one.*
2. **Resampled surfaces** (scaled, or at a fractional offset), every pixel
   they cover: the compositor repeats Vello's arithmetic, but results on a
   rounding tie (x.5) are broken by float order, which Vello's compute shader
   and the compositor's fragment shader do not share. Half-even, half-up and
   an explicit lerp were tried; none is exact. 1:1 at whole pixels is.
3. **An ancestor clip's antialiased edge** within one tile outside R: the
   inverse clip, inside the ancestor's clip layer, sends that layer's content
   through Vello's 8-bit blend stack in those tiles.

**Note (2026-11-03, #2103; not a new decision).** The 8-bit blend stack also
broke D10 inside R. A clip layer in an above slice (a box-shadow's, after a
glyph's antialiased edge) rounded the slice's translucent backdrop, alpha
included, so the result was 2 levels off in-scene. The Vello fork now keeps the
blend stack at 16 bits a channel (joeleaver/vello-fork#5). The classes above
that cite the 8-bit stack are kept as they were and have not been re-measured
with it.

The alternative, falling back to in-scene for translucent and resampled
surfaces, would have sent every letterboxed video in-scene.

**Note (measured, 2026-10-25; not a new decision).** A frame drawn **in the
scene**, resampled, is not deterministic against its own scene: Vello's
output for a resampled image depends on which other images share its image
atlas. Two in-scene windows, one with two other videos' frames in the atlas
and one without, differ in the third video's box by one level on 145 pixels
at scale 1.05 (1493 at 1.5, none at 1.0). A surface refused for the cap or
for overlap is drawn in the scene while the split ones' frames are not in the
atlas, so against an in-scene reference it shows this. The oracles bound it
at one level, inside such a frame's box only
(`gpu_split_runtime_refused_at_fractional_scale`, at 1.05 and 1.5). It is not
a split defect and nothing in the split path can remove it.

## Risks

1. **Registered but undrawn images. Resolved: free.** Vello 0.7 built its
   atlas only from the images a scene draws (`Patch::Image` entries in
   `vello_encoding`'s resolver); the override table is consulted only for
   those. Vello 0.9+ keeps images resident across renders but still copies an
   override texture only for a scene that draws it, and with rinch's patched
   `vello_encoding` (#1955) an undrawn image's atlas space goes to any image
   the current render needs, so an undrawn registration still costs nothing. Pinned in `shell/split_slices_1865_tests.rs`: a registered texture
   that is then destroyed raises no error through renders whose scene does
   not draw it, and the control, a scene that does, raises one. RADV and
   lavapipe agree.
2. **Binary coverage at whole-pixel edges. Resolved, with D10.** Measured on
   the Radeon 890M (RADV) and on lavapipe, Msaa16 (the desktop's AA):
   - A clip on whole device pixels (direct, inverse, under an integer
     translation) leaves every pixel exactly in or out, on both. The control,
     half a pixel off the grid, leaves partial pixels.
   - Below against in-scene, over six placements of R (on and off the tile
     grid, across a rounded fractional ancestor clip): RADV rounds 46 pixels
     by exactly one level, all on translucent or antialiased after-content
     within one tile of R's edge, outside R; lavapipe rounds none. The
     control, R half a pixel off the grid, is off by more than 8 levels.
   - On lavapipe an **even-odd** clip nested in another clip renders wrongly
     (pixels left of R lost their after-content, about 24 levels off), while
     the same clip as a backwards-wound **non-zero** path is right on both.
     The inverse-R clip is therefore non-zero.
     The cause is Vello's, not lavapipe's (found for D9): its MSAA even-odd
     fill clears workgroup memory with no barrier after the previous fill's
     reads, which lavapipe's 8-wide subgroups lose every time; a barrier in
     a patched `vello_shaders` cures it. rinch's own rings are non-zero since
     (`docs/internals/paint-and-damage.md`, "Rings are filled non-zero").
3. **Sampling equality for scaled frames.** Video letterboxed into a
   different size is resampled by Vello in-scene and by the compositor's
   sampler in a split. These must agree to ±1, which means the same filter
   and the same pixel-centre convention. Unscaled 1:1 frames, the common GPU
   surface case, are exact either way.
4. **Encoding cost.** Ops straddling R are encoded twice. The open-stack
   mirror stores shapes on every frame that has a surface. Both are CPU
   costs, measured in PR 2 with the perf counters.
5. **Frame scheduling.** A surface-only frame must composite and present
   with `GpuFrame::Unchanged`. Today the surface node's paint-dirt is what
   forces a present. Frame pacing for continuous surfaces (#1861) must not
   regress.
6. **#1866 lands in parallel** on the viewport paint code and the base-layer
   order. Re-read its PR before PR 3.
7. **Device lost and resize** recreate the slice textures. Resize is already
   a full paint.
8. **Perf baselines.** New counters (slices rendered, placements, fallbacks
   by reason) are unlisted, hence `0`, in documents without surfaces. Shell
   scenarios with a surface move, and the PR says why for each, per the
   baseline contract.

9. **For PR 3, from the #1887 review.**
   - **Transform precision when a scene is appended under a transform.**
     Vello multiplies `append`'s transform into each encoded transform in
     f32; an in-scene image appended that way is placed by an f32 product,
     the split's by kurbo's f64 one cast once. The runtime appends the drag
     ghost under a translation only; anything appended under a scale must
     be routed with its product computed as Vello does, or refused.
   - **A non-sRGB view.** `RenderSurface` textures carry an
     `Rgba8UnormSrgb` view format; the compositor must be handed the plain
     `Rgba8Unorm` view, or every texel is decoded from sRGB on load.
   - **R clipped to the window.** `region` is `u32`: a surface partly above
     or left of the window must have R clipped before the cast (the
     compositor clamps to the target, which does not help a negative
     origin).

## PR sequence

1. **Compositor primitives and the oracle harness.**
   - `blit_surface` (source-over, premultiply flag, fitted rect, axis
     transform, scissor or mask) and the region-limited over pass.
   - The forced-placement test harness.
   - The binary-coverage test (*Risks* 2) and the registered-image cost
     measurement (*Risks* 1).
   - No runtime change.
2. **Painter split in rinch-dom.**
   - `Painter::split_surface`, the Vello painter's open-stack mirror,
     routing, the inverse-R re-push and the mask scene.
   - The refusal reasons, and taint.
   - CPU tests in CI: op counts per slice, balanced scenes, each refusal.
   - Not wired to the runtime.
3. **Runtime wiring.**
   - `SurfaceRoute` placement, `build_gpu_frame` returning slices, the
     desktop composite, per-slice damage, surface-only frames without Vello.
   - `presented_texture`, the debug note, counters and baselines.
   - The GPU oracle matrix and its positive controls.
   - `RenderSurface` GPU frames only.
4. **Video on the split path,** through upload and `blit_surface`, and its
   oracle cases (letterbox scaling, *Risks* 3).
5. **The memory cap (D6)** and the lavapipe job (if D9b). Docs:
   `docs/internals/game-engine.md` and `paint-and-damage.md`, and the user
   guide's note that GPU surfaces cost about the same as a layer.

Each PR stands alone and keeps the in-scene output. Until PR 3, nothing
routes to split.
