# Animation frame scheduling

**Status:** Decided (issue #3318). Joe chose (a), as recommended, on
2026-12-10; it is implemented in PR #3327. (b) is deferred until a real
app's profile asks for it; the two follow-ups are their own issues.
**Scope:** how the desktop shell (GPU and software) decides when a running
CSS animation costs a frame. Transitions (since #3344), rinch-web (the browser runs its own
animations) and the embed API's `next_wake` follow from the choice.

## The problem, measured

rinchmon's history graph scrolls by `transform: translateX` at less than a
pixel a second. `examples/anim-scroll-probe` reproduces it: a 600-sample
`<polyline>` scrolled 0.6 CSS px/s by `@keyframes`. It ran as a release build
on Wayland on a 144 Hz display, 3 runs of 20 s each after a 5 s warm-up,
counting presented frames with `RINCH_PERF=1` and reading CPU from `/proc`.

| | paints/s | CPU |
|---|---|---|
| develop, GPU | 141.5 – 143.8 | 6.1 – 10.8 % |
| develop, software | 1945 – 2488 (unpaced, #3317) | 95.2 – 99.2 % |

That works out to about **0.4–0.6 ms of CPU per frame**: tick, restyle,
paint, encode and present. The output changes about 2.4 times a second (one
quarter-pixel step), so 98% of those frames draw the same pixels as the
frame before.

## Options

### (a) Output-change scheduling

Each tick compares every new sample with what the node presents now, at the
precision the painters draw at:

- colours at RGBA8;
- opacity at 8-bit alpha;
- transforms and box lengths at 0.25 device px;
- font-size and SVG geometry exactly.

A node is dirtied and a frame requested only when something would draw
differently. The tick also works out when the next change is due: it samples
ahead at 240 Hz for up to 250 ms, never past a delay end, an iteration end or
the active end. The shell sleeps until then (`WaitUntil`, `next_wake`, the
Android poll timeout).

- **rinchmon's case (measured, PR #3327):** 2.40–2.45 paints/s, 0.30–0.45 %
  CPU on GPU, and 0.20–0.30 % on software.
- **A fast animation** (a spinner, a slide-in) changes every frame and still
  draws every frame. It gains nothing, but loses nothing either: the extra
  cost is one sample comparison per animated property.
- **Cost:** about 750 lines in `rinch-dom/src/animation/` and about 60 in the
  shell. No new API is required; `set_animation_motion_tolerance` is
  optional.
- **Risk:** a value that changes the output in a way the per-family rule does
  not model would be skipped. That is why the rule is exact wherever the
  painter's precision is not known: SVG, font-size, anything inside an
  `<svg>`.

### (b) Compositor-style animation

A transform or opacity animation re-composites a cached layer, as browsers
do, instead of restyling and repainting.

- **rinchmon's case:** frames still arrive at vsync, 142 a second. The CPU
  per frame falls, perhaps by half, since restyle and the Vello scene
  encoding go. But the present, the GPU composite and the wakeups stay. The
  +16 W comes mostly from keeping the GPU and display pipeline busy at the
  full rate, and (b) does not remove that. Estimate, not measured: 3–5 % CPU,
  with power barely changed.
- **Fit:** #1865's split layers are built for a GPU *surface*: one below
  slice, a texture, and an above slice for region R. An animated element
  would need its subtree painted into its own texture, plus a composite step
  for each frame that applies the matrix or alpha. That is a third layer kind
  in `composited_frame.rs` and a new cache-invalidation story: any change
  inside the subtree must repaint its texture. The software painter has no
  layer textures at all. It would need its own retained-layer cache, or it
  would get nothing from (b).
- **Cost:** large. It is a renderer project, with a pixel oracle like
  #1865's and two backends.
- **What it buys:** cheaper frames for animations that genuinely change every
  frame. It complements (a); it does not replace it.

### (c) Frame-rate policy

- **App or per-element cap** (say 30 Hz): rinchmon would draw 30 times a
  second instead of 142, about 1.5–2 % CPU by the per-frame cost above. That
  is still roughly 12 times (a)'s frame count, and smooth animations become
  visibly choppy. A cap is useful as an opt-in (a battery saver, a
  background dashboard), but as a default it trades smoothness for power
  without knowing whether anything changed.
- **Throttle when hidden or occluded:** today a minimized or occluded window
  keeps ticking. `Current::Occluded` only skips the present, and Wayland
  merely stops frame callbacks. Pausing the animation clock while the window
  cannot be seen costs little (window-state plumbing, with the clock rebased
  on show). It is independent of (a) and (b) and saves everything while
  hidden. Chrome does this.

### (d) Combinations

| | rinchmon paints/s | rinchmon CPU | fast animation | cost |
|---|---|---|---|---|
| today | 142 | 6–11 % | full rate, full cost | — |
| (a) | 2.4 | 0.3–0.45 % | unchanged | small (built) |
| (b) | 142 | ~3–5 % (est.) | cheaper frames | large |
| (c) cap 30 | 30 | ~1.5–2 % (est.) | choppy | small |
| (a) + hidden throttle | 2.4 visible, 0 hidden | ≤ 0.45 % | unchanged | small |
| (a) + (b) | 2.4 | 0.3–0.45 % | cheaper frames | large |

## Recommendation

**(a) now, as built in PR #3327**, with two follow-ups as their own issues:

1. **Pause animation clocks while the window is hidden or occluded** (from
   (c)). It is cheap, it is what browsers do, and it covers what (a) cannot.
2. **An optional app-level maximum animation rate** (from (c)), off by
   default. It fits on top of (a): the deadline becomes the later of the next
   change and the last frame plus 1/cap.

Both follow-ups are built (#3328, #3329): hidden windows tick nothing, with
the timeline running on as in Chrome rather than rebased on show, and
`App::max_animation_rate` is the cap. See `docs/internals/reactive-rendering.md`,
"Hidden windows and the rate cap".

Transitions were left out of (a) at first and drew every frame they ran;
#3344 put them through the same judge and look-ahead, and gave the judge an
SVG rule (a shape's lengths through its `viewBox`, transforms and
`pathLength`), so an eased dial draws only the frames that move its dash.

Do (b) only if a profile of a real app shows fast transform or opacity
animations costing too much per frame. It is the most expensive option, and
it does not fix rinchmon, whose problem is frames that change nothing, not
frames that cost too much.
