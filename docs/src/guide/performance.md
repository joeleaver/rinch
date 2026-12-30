# Measuring Performance

Rinch counts the work each frame does. Every document carries a fixed set of
per-frame **counters**: elements cascaded, Parley layouts shaped, whole-document
IFC setup passes, Taffy computes, full repaints and why, pixels repainted, hit
tests, effect runs, and a few phase timings. The counters are always compiled
in. An increment is one store into memory the document already owns, so
reading them costs nothing you would notice.

Prefer the counters to timings when you want to prove that a change made
something cheaper. Timings move with the machine's load. A counter moves only
when the code does different work: "a colour-only hover now runs 0 Taffy
computes instead of 1" means the same thing on every host.

There are three ways to read them.

## `RINCH_PERF`

Set `RINCH_PERF` (any value) and every completed frame prints one line to
stderr: the phase times, then every counter that is not zero.

```text
$ RINCH_PERF=1 cargo run --release -p ui-zoo-desktop
[PERF] frame 212: style 0.08ms layout 0.02ms paint 1.41ms present 0.35ms | style_resolves=1 elements_cascaded=3 ... repaint_partial=1 repainted_px=41236 surface_px=1382400 ...
```

The variable is read once, the first time a frame ends.

**Every window prints its own frames** (#2657), numbered in its own sequence.
The main window's lines keep the form above. Every other window's lines — an
`open_window` or `Window { … }` window, and so every window of an
`App::windowless` app — carry its id (`WindowHandle::id()`), and a window says
which it is once, when it opens:

```text
[PERF] window 3 opened: title="Panel" app_id="org.example.panel" output="DP-2"
[PERF] window 3 frame 1: style 0.40ms layout 1.10ms paint 0.90ms present 1.20ms | ...
[PERF] frame 17: ...
[PERF] window 3 frame 2: ...
[PERF] window 3 closed
```

The `opened` line's form, for a reader that parses it: after `opened:` come
`key=value` fields separated by single spaces, in the order `title`, `app_id`,
`output`, `output_id`. Each value but `output_id`'s is a double-quoted string written with Rust's `Debug`
escapes (`\"` for a quote, `\\` for a backslash, `\n`, `\r`, `\t`,
`\u{…}` for other control characters). A space in a value stays inside its
quotes and a quote in it is escaped, so the fields split cleanly. `title` is always present (`""` when the window has
none). `app_id` and `output` are left out entirely — no key, no value — when
the window's props name none (`output` is `WindowProps::output`, else its
layer surface's). `output_id` is there only for a layer surface placed by
`LayerSurface::output_id` (#2658), as a bare decimal number (`output_id=52`);
`output` is then that output's name in `outputs()`, left out when it has none,
so an unnamed output is told apart by its id: `output="DP-2" output_id=51`, or
`output_id=52` alone.

**A window's line carries its own reactive work** (#2798): the runs of the
effects its document made, the signal writes made under it (in its handlers,
its effects and the timers it armed) and the `ReRender`s it queued. A write in
window A's handler that wakes an effect of window B is a `signal_notifies` on
A's line and an `effect_runs` on B's. Work under no document (a write from
`main`, a closure a worker thread queued, a timer armed outside any document,
the code of a windowless app's root or of DevTools, neither of which prints
frames) is on no window's line while the app has several windows. It is on a
line of its own, printed at the end of an event-loop turn that had some:

```text
[PERF] window 3 frame 7: ... effect_runs=2 signal_notifies=1
[PERF] window 4 frame 7: ... paint_cached_frames=1
[PERF] pass 5: style 0.00ms layout 0.00ms paint 0.00ms present 0.00ms | signal_notifies=2
```

The `pass` lines are numbered in their own sequence, one per turn that had
such work. The window lines and the pass lines together count each unit of
work once, so a sum over them is the thread's total. An app with **one** window
prints no pass lines: that window's frames carry the work of nobody as well,
as they always have, since the window and the thread are then the same.
`rinch::perf::pass()` reads the passes' counters.

A frame a hidden window
painted for `prepare_current_window` (#2633) is a *prepared* frame, in the same
two forms: `[PERF] prepared N:` for the main window, `[PERF] window 3
prepared N:` for another, numbered apart from its presented frames. So "the
first frame of the panel on DP-2" is the first `[PERF] window <id> frame` line
after the `opened` line naming `output="DP-2"`.

A software window whose buffers the idle trim gives back
(`WindowProps::idle_trim`, see [Memory of an idle
window](windows.md#memory-of-an-idle-window)) says so, and says so again when
its next present allocates them (#2852):

```text
[PERF] window 3 frame 40: ...
[PERF] window 3 trimmed
[PERF] window 3 untrimmed
[PERF] window 3 frame 41: ...
```

`trimmed` is printed when the trim releases the buffers, about the idle period
after the window's last present. That happens at the event loop's wake, or
during a redraw that presents nothing (a configure, or an input method's
redraw), and in that case it comes before that redraw's frame line. `untrimmed` is printed by the first present
after it, the one that makes the buffers again, before that frame's own line:
the frame after it is the one that paid for the allocation. The main window's
lines take the form its frames do, `[PERF] trimmed` and `[PERF] untrimmed`. A
window with `IdleTrim::Never`, a GPU window, and a window whose surface does
not keep its contents (the trim applies only on Wayland) print neither.

Whether a window will say `trimmed` at all, and when, is printed before its
first presented frame's line, when its software presentation is made (#2917),
and again when it is shown after a hide:

```text
[PERF] window 3 idle_trim=2000ms
[PERF] window 3 frame 1: ...
```

`idle_trim=<n>ms` is the idle period after the window's last present at which
it trims (fractions of a millisecond are kept, `idle_trim=1.5ms`).
`idle_trim=never` is a software window that will not trim: one opened with
`IdleTrim::Never`, or one whose surface does not keep its contents. A GPU
window never trims and prints no `idle_trim=` line. So a tool waiting for the
idle trim before it measures an idle window waits for `trimmed` from exactly
the windows that printed a period. The main window's line is
`[PERF] idle_trim=…`.

On the desktop, one redraw is one frame. On Android, one pass of the loop that
tries to present a frame is one frame. On an embedded `RinchContext`, one
`update()` plus the `scene()` call that follows it is one frame.

## The `perf_stats` MCP tool

With the `debug` feature enabled, the `perf_stats` MCP tool (debug-protocol
command `perf_stats`) returns this JSON:

```json
{
  "frames": 212,
  "prepared_frames": 0,
  "last_frame":    { "elements_cascaded": 3, "taffy_root_computes": 0, ... },
  "current_frame": { ... },
  "total":         { ... },
  "windows": [
    { "window": 1, "main": true,  "title": "App",   "app_id": null, "output": null,
      "frames": 212, "prepared_frames": 0, "last_frame": { ... }, "total": { ... } },
    { "window": 3, "main": false, "title": "Panel", "app_id": "org.example.panel", "output": "DP-2",
      "frames": 40,  "prepared_frames": 1, "last_frame": { ... }, "total": { ... } }
  ],
  "pass": { "passes": 3, "last_pass": { ... }, "total": { ... } }
}
```

The top-level fields are the main window's, as before; `windows` lists every
open window, the main one first (#2657). A windowless app has no main window:
it answers only `windows`. `pass` is the work no window's frames carry, the
`[PERF] pass N` lines (#2798): `passes` counts them, and with one window it
stays at `0`. `reset: true` zeroes every window's counters and the passes'.

Each object holds every counter, keyed by the counter's name. Pass
`reset: true` to zero the counters after they are read. That gives you a way to
measure a single interaction:

```text
perf_stats(reset: true)       # start from zero
click(x: 120, y: 340)         # the interaction
wait_frame()
perf_stats()                  # `total` now covers only the click and its frames
```

This is the tool to use for measurements. The DevTools panel is a poor
substitute, because while it is open it rebuilds its own tree view on every
dirty frame of the app, and that work shows up in what you measure.

## From code

- **`RinchDocument`** (`rinch_dom`): `doc.tree.perf` is a
  `rinch_dom::perf::PerfCounters`.
  - `frame()` returns the frame in progress.
  - `last_frame()` returns the last frame that ended.
  - `total()` returns everything counted since the last reset.
  - `end_frame()` closes the current frame.
  - `reset()` zeroes everything.

  A document that nothing drives never ends a frame, so `frame()` then covers
  everything since the last `reset()`.
- **`RinchApp`**: `last_frame_perf()`, `total_perf()`, `reset_perf()` and
  `end_perf_frame()`.
- **`RinchContext`** (embed): `perf_last_frame()`, `perf_total()` and
  `reset_perf()`.

`rinch::perf` re-exports the module, and on the desktop adds
`rinch::perf::windows()`: a `WindowPerf` per open window (its `WindowHandle`,
whether it is the main one, its title, app id and output, `frames`,
`prepared_frames`, `last_frame` and `total`), and `reset_windows()`. Each counter is a `Counter` variant with a
stable `name()`. `FrameStats::to_json()` and `FrameStats::summary_line()`
produce the two output formats shown above.

```rust
use rinch_dom::perf::Counter;

doc.tree.perf.reset();
doc.set_attribute(row, "class", "row selected");
doc.resolve_layout(800.0, 600.0);
let frame = doc.tree.perf.end_frame();
assert_eq!(frame.get(Counter::TaffyRootComputes), 0, "a colour change must not lay out");
```

### GPU time of a paint

The counters time the CPU. For the GPU, `App::measure_paint_gpu_time(true)` has rinch time its own
drawing, and `rinch::paint_gpu_time()` answers with the newest time: see
[Is it the interface or your own drawing that is slow?](game-engine.md#while-the-interface-is-busy-presenter_thread)

## Memory the start leaves resident

Starting an app runs code it never runs again: the dynamic linker, the
Vulkan loader probing every installed driver, the GPU driver and LLVM
initializing, font discovery, the first layout. On Linux, every page of
that code stays mapped, and counts in the app's resident memory, until the
kernel needs the memory back. On a machine with memory to spare, that is
never. So two seconds after the first frame (or after the font warm-up, if
it is still running), rinch unmaps the code and read-only data pages of the
program and every library it loaded. They stay in the page cache: whatever
the app still runs is mapped again the next time it runs, at the cost of a
minor fault, with no disk read. On the memory probe's `monitor` scene:

| | at start | after 300 steps |
|---|---|---|
| GPU renderer | 137 → 46 MB | 144 → 63 MB |
| software renderer | 49 → 24 MB | 58 → 42 MB |

It takes 4–10 ms, once, and mapping back what the app still runs costs no
measurable frame time. Under `RINCH_PERF` it says what it did:
`[PERF] startup pages: 103.5 MB of file pages resident before, 6.9 MB after (302.3 MB advised, 7.6 ms)`.

- `App::release_startup_pages(false)` turns it off, and
  `RINCH_RELEASE_STARTUP_PAGES=0` (or `1`) overrides the app's choice.
- `rinch::memory::release_startup_pages()` does it on demand: after an app's
  own lazy start-up work, for instance. It returns what it advised and the
  file-backed resident memory before and after.
- It skips every page the process has written, resident or swapped out,
  as `/proc/self/smaps` shows it when the release runs. Under a debugger or
  other tracer, or without `/proc`, it does nothing. An app that patches its
  own code at run time should turn it off. It runs on the UI thread.
- It runs on Linux with glibc. Elsewhere it does nothing.

The detail and the alternatives measured are in
`docs/internals/memory-gpu.md`, "(a2)".

## Animations draw only what changes

A running CSS animation costs a frame only when its next sample would be drawn
differently from the frame on screen. A position or length (a `transform`, a
`width`, a margin) is drawn once it has moved a quarter of a device pixel or
more; a colour once a channel moves by one 8-bit level; an opacity once its
8-bit alpha changes. Between those, the loop asks for no redraw and sleeps
until the next change is due, or until the animation reaches the end of its
delay, an iteration or its run, so the end of an animation lands on time. An
animation that moves a fraction of a pixel a second, such as a slowly
scrolling graph, is painted a few times a second instead of at the display's
rate. A fast one is still drawn every frame.

A quarter pixel is the precision rinch places glyphs and path edges at
already. To draw every change however small, set the tolerance to `0`:

```rust
doc.set_animation_motion_tolerance(0.0); // `RinchDocument`, device pixels
```

Inside an `<svg>`, a shape's `stroke-width`, `stroke-dashoffset`, `cx`,
`cy`, `r`, `rx`, `ry`, `x`, `y`, `width` and `height` are measured the same
way, through the `viewBox` and the transforms above the shape, and a dash
offset along the path through its `pathLength`. `font-size`, `visibility`,
`stroke-dasharray`, a path's `d`, and a `transform` inside an `<svg>` are
drawn on any change.

CSS transitions follow the same rules: a transition draws a frame only when it
moves what is on screen, and its last frame, at its end value, is always
drawn on time. A dial whose dash eases a few pixels draws those few pixels'
worth of frames, not one per display refresh. A transition of a property that
an animation holds (a paused one, or one that fills) is not on screen and draws
none. The internals are in
`docs/internals/reactive-rendering.md`, "An animation draws only what
changes" and "Transitions are paced the same way".

### What an animation leaves behind

An animation that fills forwards holds its last value for as long as it is
declared, and one that ends at `opacity: 0` leaves an element that is laid out
and drawn as nothing. `RinchDocument::property_value` tells that element from
one that is transparent by its own style, or still on its way:

```rust
use rinch_dom::PropertyValueSource;
use rinch_dom::transition::TransitionProperty;

let opacity = doc.property_value(node, TransitionProperty::Opacity);
if let Some(v) = opacity
    && v.source == PropertyValueSource::EndedAnimation
{
    // `v.current` is what the finished animation holds,
    // `v.own` what the element's own style gives.
}
```

It answers for every property a transition can move, about the last frame:
`current` is the value the element was laid out and drawn with. It is `None`
for an element that was removed or has not been laid out yet, and for a value
that cannot be animated, such as a gradient `background`. The other sources
are `Own`, `Transition` and `Animation` (running, paused or in its delay).
An `!important` declaration wins over an animation, as in a browser, and the
source is then `Own` while the animation runs on.

### Hidden windows

A window that cannot be seen draws no animation frames and does not wake the
event loop for its animations: minimized, fully covered, on another workspace
or output the compositor reports as not shown, or hidden by the app
(`WindowHandle::hide`, `hide_current_window`). The animation timeline keeps running, as a hidden
browser tab's does, so when the window is shown again every animation and
transition is where it would have been, in the first frame: an animation that
ended while hidden shows its `forwards` fill (or the cascaded value without
one), and a transition shows its end value. Nothing is replayed.

Which windows count as hidden depends on what the platform reports:

| platform | hidden when |
|---|---|
| Wayland | the compositor suspends the window (`xdg_toplevel` `suspended`: minimized, on another workspace, fully covered in compositors that report it) |
| X11 | it is unmapped (minimized or on another workspace, in window managers that unmap such windows; some compositing ones do not) or fully obscured (`VisibilityNotify`, which compositing window managers rarely send) |
| macOS, iOS | the system reports it occluded |
| Windows | it is minimized |
| Android | it has no surface (in the background) |
| any | the app hid it |

Wayland layer-shell windows (bars, overlays, wallpapers) and popups are never reported hidden, so they keep animating.

An embedding host tells rinch with `RinchContext::set_occluded`. To keep
animating anyway, for an app that records its window, say:

```rust
App::new(app).animate_while_hidden(true).run();
// or while running:
rinch::set_animate_while_hidden(true);
```

### A maximum animation rate

Off by default. An app can cap how often its CSS animations and transitions
draw. The cap applies to every window, each on its own: a window draws at
most `hz` animation frames a second.

```rust
App::new(app).max_animation_rate(20.0).run(); // at most 20 frames a second
// or while running, for a battery-saver mode:
rinch::set_max_animation_rate(Some(20.0));
rinch::set_max_animation_rate(None);         // off again
```

Under the cap a turn of the loop ticks animations only once `1 / hz` has
passed since the last frame they drew, and the loop sleeps until then. The
end of an animation's run, of its delay and of a transition is never held
back, so fills land on time. The cap costs smoothness: a spinner capped at 20
moves in 20 steps a second on any display. It suits apps that sit open in the
background, such as dashboards and system monitors. Other redraws (typing,
scrolling, hover) are not capped.

## The counters

| Group | Counter | What it counts |
|---|---|---|
| Style | `style_resolves` | `resolve_styles` calls, including the synchronous one each DOM insertion makes |
| | `elements_cascaded` | Elements that went through a full selector match and cascade |
| | `elements_recascaded` | Elements cascaded again with the rules their last match found, without matching selectors: a descendant re-cascaded only because an inherited value above it changed, or a node whose `color` / `font-size` animation sample moved (#2571) |
| | `style_nodes_visited` | Nodes the style walk visited, including cached ones |
| | `pseudo_element_passes` | `::before`/`::after` resolutions: one per cascaded element for each of the two that some stylesheet has a rule for, so none in a document with no such rule |
| | `full_restyles`, `full_restyle_{viewport,theme,stylesheet,dpr,root_font_size,root_line_height,media_fonts}` | Requests for a whole-document restyle, in total and by reason (`media_fonts`: a font registration that flips a media query in `lh`, `ex`, `ch`, ..., #3710). Requests for different reasons can share one walk (a theme change that also changes the root font-size counts twice); a second request for a reason the owed walk was already asked for is the same restyle and is not counted again (a colour-scheme change under a following theme, #3430). A resize counts under `viewport` only when it flips a media query's answer |
| | `style_invalidations` | Elements whose attribute or state change Stylo's invalidator examined — one per changed element per resolve. What it restyled shows in `elements_cascaded` |
| | `relative_invalidations` | Elements the `:has()` invalidation examined (#3551): one per run of Stylo's relative-selector invalidator, plus each child a child-list change looked at for a `:has()` reading a position: the neighbour of the change for `:first-child` / `:last-child`, the children on the side an `:nth-*` index counts from (#3580). `0` in a document with no `:has()` |
| | `viewport_unit_restyles` | Elements a resize that flipped no media query restyled because their last cascade resolved a `vw`/`vh`/`vmin`/`vmax` (each with its subtree). A resize restyles nothing else |
| | `full_style_walks` | `resolve_styles` walked from `<html>`, because a whole-document restyle asked it to (a stylesheet, theme, device-pixel-ratio or media change, and the very first resolve) |
| | `taffy_style_syncs` / `taffy_style_changes` | Nodes synced to Taffy, and how many of those actually changed their Taffy style |
| Text | `shape_measure_ifc` / `shape_measure_text` | Parley layouts built inside the Taffy measure function |
| | `ifc_rebreak_at_width` | Parley layouts an IFC root's measure built a second time, at the width it answered: a box sized by its content wider than the room it was offered has the lines of its own width (#2425). None when the room's lines have no soft wrap and no atomic inline: they are already those lines (#2540) |
| | `shape_ifc_build` | Parley layouts built by `build_ifc_layouts` (the layouts paint uses) |
| | `text_layouts_evicted` | IFC roots whose shaped lines were dropped because paint stopped drawing them, or never drew them (`rinch_dom::text_residency`) |
| | `text_layouts_restored` | Evicted IFC roots shaped again: drawn by paint again (scrolled back into view), or read by a hit test or a query. Not counted in `shape_ifc_build` |
| | `text_restore_mismatches` | Restored roots whose lines were not the dropped ones, laid out again. A finding whenever it is not 0 |
| | `relative_span_refreshes` | IFC roots whose kept lines had their relative inline offsets moved without a rebuild (an inset change, a containing block's new height) |
| | `shape_atomic_inline` | Parley layouts built while sizing an `inline-block`/`-flex`/`-grid` box |
| | `ellipsis_builds` | `text-overflow: ellipsis` cuts found, one per laid-out root with an overflowing line (the cut is drawn at paint, #1100) |
| | `ellipsis_shapes` | layouts those cuts shaped: the "…", 1 per cut however many lines it ends |
| | `shape_paint` | Parley layouts built by paint itself: input values, `<select>` labels, the fallback for uncached text |
| | `shape_form_control_metrics` | Parley layouts built to find an `<input>` / `<textarea>`'s primary font, whose average character width times `size` / `cols` is the control's intrinsic width (#1177): one per control when first sized and when its font family, weight or style changes |
| | `shape_select_label` | Parley layouts built to size an auto-width `<select>` from its widest option label: one per label, only when its labels, font, `letter-spacing`, `word-spacing` or `text-transform` changed since it was last sized; and, uncached, one per label each time the desktop native popup opens (to size the panel to its widest row) |
| | `ifc_measure_cache_hits` | IFC measures answered from the per-root measure cache without shaping |
| | `ifc_measure_invalidations` | Roots whose cached measures a restyle or content change dropped (O(1) each) |
| | `ifc_signature_changes` | Roots a structural pass found new or changed, and so re-measures; every other root keeps its cached measures and paint layout |
| | `ifc_hang_passes` / `ifc_hang_lines` | Parley layouts broken a second time to commit lines again where CSS ends them: a soft wrap next to an inline element's padding (#1426), at a `white-space` seam around atomic inlines or `pre` spaces (#1238, #1243), after an inline box parley placed by its emergency branch (#1081), or in overflowing `break-spaces` spaces (#1043) — at most one per layout, however many lines it fixes — and the lines those passes re-broke. Until parley 0.12 they also hung preserved spaces, moved breaks off hung NBSPs and fixed trailing white space and justification (#1018, #1218, #1042, #1056); parley does those itself now |
| | `ifc_unglue_rebreaks` | Breaks of one line made to move a line break parley put after an overflowing no-break space (#1218): a handful per such line, logarithmic in the length of an NBSP-glued chain (a galloping search). parley 0.11.1 hung such an NBSP; 0.12 does not, and no shape in the suite reaches it now |
| | `ifc_phantom_rebreaks` | Parley layouts broken once more to drop the empty line parley commits after a forced break — a `<br>`, a preserved newline — that ends the text (#1172; CSS makes a line after the last forced break only when something follows it). Every layout of a paragraph or text leaf that ends in a forced break pays one. (A paragraph ending in an inline box too wide for its line paid one too, and its min-content measure always did, until parley stopped leaving an empty line after the box, #1050 / #2944.) |
| Layout | `layout_resolves`, `layout_skipped_paint_only`, `layout_skipped_text_only` | `resolve_layout` calls, and how many of them took each early return |
| | `text_writes_cut_off`, `text_writes_relaid_out` | Text writes checked against their box's logged measures (#3313): those whose box measured the same, so nothing above it was laid out, and those whose answers changed, so the compute ran. A box's first write is neither (it arms the check) |
| | `ifc_setup_passes` | IFC structural setup passes, scoped or whole-document |
| | `ifc_scoped_passes`, `ifc_scope_containers`, `ifc_scope_nodes` | Passes scoped to the formatting containers a structural change reached, and how many containers and nodes they set up again. Everything else keeps its splices, boxes, marks and Taffy cache |
| | `text_leaves_made`, `text_leaves_freed` | Taffy leaves a structural pass made for text that may be laid out by Taffy (a flex or grid item's text), and the ones the marking pass freed because an inline formatting context claimed the text. Text inside an IFC has no Taffy node; a steady `freed` beside `made` is text given a leaf only to lose it in the same pass |
| | `ifc_full_passes`, `ifc_full_{initial,theme,unattributed}` | Passes over the whole document, and why: the first layout, a whole-document restyle, or `IfcState::ifc_dirty` written directly with no reason |
| | `taffy_root_computes` | Root Taffy computes (the same count as `NodeTree::taffy_computes`) |
| | `taffy_measure_calls` | Calls to the measure function during root computes |
| | `inline_block_computes` | Standalone Taffy computes that size an atomic inline |
| | `calc_fixpoint_passes` | Extra computes run by the `calc(%, px)` fixpoint |
| | `abs_containing_block_passes` | Extra computes run because an absolutely positioned box's containing block — a positioned ancestor that is not its layout parent — came out of a compute at a size the box was not sized for: the document's first layout, and a resize of that block. Only a box whose *size* depends on the block (`inset: 0`, `width: 50%`) can cause one |
| | `abs_boxes_visited` | Absolutely positioned boxes resolved against a containing block the layout engine does not know — a positioned ancestor that is not the layout parent, or the initial containing block — one per box per pass that looks at it: the size check after each compute (ancestor boxes only), the placement as the layout is read back, a second placement when something between a box and its containing block moved late (an anonymous block box read back, an `inline-block` on its line — on a text-only pass too, as after a `text-align` change — a clamped scroll offset), and the placement a scroll runs. A box whose containing block is a positioned inline span is counted once more per layout by each of the two passes that follow the lines being built (its size check, and the second placement, which then covers every placed box). An absolute child of its own positioned parent is never counted; a scroll counts only when the scrolled box lies between such a box and its containing block |
| | `abs_inline_measures` | Inline formatting contexts whose lines were measured for the positioned inline spans absolute boxes hang from: once per context per set of lines, however many spans it holds. `0` in a layout that rebuilt no such line |
| | `abs_static_lookup_steps` | Looks at an inline formatting context's notes to find an out-of-flow box's static position in its lines (#632): one per box per placement, however many boxes the lines hold |
| | `list_markers_placed` | Outside list markers placed beside their item's first line (#1356): one per marker per layout that looks at it. That is a marker newly generated (its item cascaded), or one whose item had a box inside it move or resize or gain new lines. A layout that only moves whole items, such as a box above the list growing, places none |
| | `abs_inline_measure_steps` | What those measurements looked at — the context's entries and their ancestors up to its root, its line items and clusters, each span's own clusters on its first and last line. Linear in the context's size for any number of sibling spans: twice the badges in one paragraph is twice the steps (spans nested in one another each walk their own clusters) |
| Paint | `paint_frames` / `paint_cached_frames` | Frames actually painted, and redraws that reused the cached frame |
| Paint | `prepared_frames` | Frames painted for a hidden window by `prepare_current_window` (#2633) and not presented. Such a frame is printed `[PERF] prepared N:` rather than `[PERF] frame N:`, and is not one of `perf_stats`' `frames` (it reports `prepared_frames` beside them) |
| | `repaint_partial`, `repaint_full` | Software frames limited to their damage, and full repaints |
| | `repaint_none` | Software frames whose scene was marked dirty but whose damage named nothing on screen, so the pixels on screen were kept and nothing was painted (an alt-tab, a focus move onto a box no rule styles) |
| | `damage_rects` | Rects the partial repaints cleared and painted. The damage is a short list of disjoint rects (at most 32 in a software frame, which paints each in a pass of its own; at most 8 on the GPU), so two small changes far apart cost their own areas and not the span between them |
| | `repaint_full_{first_frame,resize,unattributed,region_too_large,restyle,theme,invalidated,gpu}` | The reason for each full repaint. `region_too_large`: the damage's rects add up to half the surface or more. `restyle`: the whole document was restyled (a stylesheet, the viewport, the device pixel ratio or the root font-size changed). `unattributed`: something called `RinchApp::mark_scene_dirty`, which asks for a frame without saying what changed, and nothing else named any damage. Everything the framework itself changes names its damage — a software `GameViewport` frame included, since #361 paints it inline — so on a running app this counts only an embedder's own calls, and a window re-created by the shell |
| | `repainted_px` / `surface_px` | Pixels repainted, and pixels in the surface (their ratio is the fraction of the surface repainted) |
| | `read_only_selection_writes` | IFC roots whose read-only text selection highlight was written (`RinchDocument::set_read_only_selection`): during a selection drag only the roots whose part changed, so a move across 2,000 selected paragraphs writes one |
| | `spelling_mark_writes` | Text controls whose spelling marks the spellchecker wrote (`RinchDocument::set_spelling_marks`, #2862): one per write that changed them. Zero in an app whose fields were never checked |
| | `paint_nodes_visited` | Nodes `paint_node` visited. A box that would draw nothing — outside the window, outside the damage, or outside every clip the painter has open (a scroller's rows past its viewport) — is dismissed by its parent's loop without a visit, so a scroller costs its visible rows, not its list (#910) |
| | `removal_damage_steps` | Work a removal (or a move to another parent) did to record the old pixels of what it took out: one per node, plus one per ancestor its clip-chain walk stepped through (#909). Linear in what was removed, never in what else is pending |
| | `stacking_order_builds` | Stacking sequences built, by paint and by hit testing |
| | `inline_span_line_visits` | (span, line) pairs looked at to measure what paragraphs draw past their line boxes — inline backgrounds and borders, `vertical-align`-shifted text, wavy underlines — by paint, the clip check, damage and the painted-state refresh. A span costs only the lines it is on, and a paragraph is refreshed once per frame however many of its spans changed (#1815, #1817) |
| | `inline_held_box_visits` | Boxes an inline element holds (the atomic inlines and inner elements' edge boxes in it) read to measure its fragments, in the same walks as `inline_span_line_visits`. Each line reads one entry, the union of what the element holds there, so a span around a paragraph of padded pills reads at most one entry per line, not every box on every line (#3850) |
| | `inset_shadow_mask_px` | Pixels of blurred `inset` box-shadow computed by paint, cropped to the render target, the open clips and a partial repaint's damage. Rebuilt on every paint of the box, so a caret-sized repaint inside a large shadowed panel costs about its own area here (#974) |
| | `filter_rasters` | Offscreen rasters drawn for a `filter` with `blur()` or `drop-shadow()` (#2719), one per filtered element painted, on either painter. Rebuilt on every paint of the element |
| | `filter_raster_pixels` | Pixels of those rasters: the part of the element that can show, grown by how far its filter spreads, so a small repaint inside a large blurred panel costs about its own area grown by the blur |
| | `backdrop_rasters` | Backdrops painted for a `backdrop-filter` (#2719), one per backdrop element painted: what is behind it, inside its box, painted a second time |
| | `backdrop_raster_pixels` | Pixels of those backdrops: the part of the element's box that shows, grown by the filter's reach |
| | `backdrop_cache_hits` | Backdrops drawn from the one kept from an earlier paint: nothing behind the element, within its reach, changed (#2719) |
| | `filter_cache_hits` | Filtered elements drawn from the image kept from an earlier paint: nothing inside them changed, so no raster and no filter, one image draw (#2719) |
| | `text_lines_culled` | Lines of text paint skipped without drawing a glyph, because their ink — each glyph's face bounding box where it is drawn, faux bold, a relative inline element's offset, the straight decorations — cannot reach the window, the clips the painter has open or a partial repaint's damage (#2314). Counted per pass (a shadow's pass and the text's each count). The paint cull is per node and a long paragraph is one node: before, every line was drawn, a glyph-atlas lookup per glyph |
| | `image_draws` | Images painted, on either painter (#2769): one per `<img>` whose decoded image was drawn and one per `background-image` `url()` layer drawn on an element — once per element and layer, however many tiles it repeats into or draw calls it takes. Counted after the cull, so an image outside the window, the open clips or a partial repaint's damage (a background's tiles, not just its box) counts nothing, nor does an `<img>` still showing its placeholder. SVG files count like raster images. Gradients, `mask-image`, `border-image` and live frame sources (`RenderSurface`, video, `GameViewport`) do not count, and a filtered element drawn from its kept raster (`filter_cache_hits`) does not redraw the images inside it. The first frame carrying it is the first that showed a picture |
| | `image_cache_sweeps` / `image_cache_evictions` | Sweeps of the document's image cache for pictures no node uses any more, and the entries they dropped. A sweep walks the node slab once and runs only at a layout after the cache grew past twice what the last sweep kept and past its floor (64 entries or 32 MiB of decoded pixels), so a frame that loads no new picture never sweeps. A source used again after its entry was dropped loads again |
| | `image_reductions` / `image_regrows` | Pictures a document's cache took a smaller mipmap level of in place of the pixels it held, because paint drew them at half that size or less, and pictures decoded again because they were drawn larger than the level held allows (#3234). A picture settled at its drawn size counts neither; a picture drawn at two sizes by turns is decoded again once |
| Present | `soft_presents` / `soft_presents_skipped` | Software frames copied into the window's surface, and software redraws that presented nothing because the surface already showed that frame (a Wayland surface keeps its last buffer; a configure at the same size changed no pixel, #2698) |
| Glyphs (both painters) | `glyph_atlas_hits` / `glyph_atlas_misses` | Glyphs drawn from the glyph-mask atlas, and glyphs rasterised (then kept). A mask is per font, device size and quarter-pixel x position, so a glyph moved by a fraction of a pixel can miss. A steady frame has no misses |
| | `glyph_atlas_uploads` | GPU only: masks a Vello scene drew for the first time (each becomes the image Vello uploads once and keeps while it is drawn). Vello's own re-uploads, after a renderer is made again or its atlas ran short, are not counted |
| | `glyph_atlas_evictions` | Masks dropped to keep the atlas within its budget (32 MiB accounted, shared by every painter on the thread). A frame's own masks, and what the last frames drew, are never dropped, so a screen bigger than the budget overshoots it rather than re-rasterising; evictions happen when what is drawn changes (scrolling through many distinct glyphs, sizes or fonts) and the old masks exceed the budget. Zero on a UI that stays within it |
| | `glyph_outline_fallbacks` | GPU only: glyphs drawn as outlines rather than from the atlas: runs in a face with colour glyphs (emoji), text over 64 device px, text under a rotation, skew or uneven scale, synthetic italic, a non-solid brush, a glyph swash cannot render, and text whose size is animating (`font-size`, `scale()`), until it settles |
| Software painter | `clip_masks`, `clip_mask_px` | Clip masks pushed, and the mask pixels they were filled and intersected over (each clip's own bounds, not the surface; none for a clip that fully covers the clip enclosing it, which a scroller around a partial repaint does, and no intersection for one lying wholly inside the enclosing clip's fully covered area). An element with an outer `box-shadow` its border box escapes — any offset shadow, Mantine's `sm` included — pushes one, around all its shadows, to keep them out of the box (#976) |
| | `paint_layers`, `layer_px` | Opacity layers opened, and the layer pixels composited back (the part of each layer anything was drawn into) |
| | `paint_surface_allocs` | Surface-sized masks and layer pixmaps allocated rather than reused from the painter's pool. Zero in a steady state |
| | `paint_surface_trims` | Pooled masks and layer pixmaps released at the end of a frame because none of the last 8 frames needed that many at once |
| | `image_premultiplies` | Images premultiplied at draw time. A cached `<img>` or `background-image` is premultiplied once, on its first software paint; a live frame source (`RenderSurface`, video, `GameViewport`) on every draw — unless every pixel of the submitted frame was opaque, which `submit_frame` checks on the submitting thread |
| | `background_tile_rasters` | Background layers painted as one repeating pattern whose tile was rasterised this frame (#468): a new image, gradient or tile size. A repaint that leaves the layer alone is a cache hit, not a raster |
| | `background_tile_cache_hits` | Background patterns whose rasterised tile came from the document's tile cache (at most 32 MB, least recently used evicted first; a tile unused for 60 painted frames is released) |
| | `opaque_image_copies` | Opaque frames copied straight into the surface instead of sampled: no rotation or skew, a positive scale, destination edges on whole pixels, and no clip partial where the frame lands. Byte-identical to the sampled draw (`opaque_image_copy_tests`) |
| | `rect_erases` | A `GameViewport` clearing its box (#1866) done as a plain transparent rect fill: a square box under no rotation, skew or clip mask. Any other erase blends a path `destination-out`, about thirty times the cost at 1080p |
| | `split_frame_uploads` | GPU window: video frames uploaded for the split compositor (#1865), one per new frame of a video composited outside the scene. A video drawn in the scene (hidden, culled, inside an opacity group, overlapping an earlier split surface) uploads none |
| | `presenter_pixels_copied` | GPU window with [`App::presenter_thread`](game-engine.md#while-the-interface-is-busy-presenter_thread): pixels of the interface copied for the presenter thread. What the paint changed, and what the copy it writes into had missed. 0 without the thread |
| | `composited_frames_dropped` | The same windows: frames `on_frame_composited` handlers were too slow for, and missed |
| | `split_below_kept` | GPU window: regions of split surfaces that a partial frame left as they were in the UI texture, because every change inside them was painted after the surface (a video's controls, a label over a game): only their above slices are rendered again (#1865 S4) |
| | `split_hoist_walk_nodes` | GPU window, frames with a surface kept split: nodes walked to find a negatively z-indexed descendant hoisted out of a changed box (at most 256 a box), which keeps that change from being placed after the surface (#1865 S4) |
| | `gpu_renderers_built` | GPU window: Vello renderers built for it, its pipelines. One when the window first presents on the GPU. A window hidden and shown again keeps its renderer and makes only a new surface (#2545), so a show counts none, unless the kept renderer cannot present to the new window |
| GPU painter | `vello_clip_tiles` | An estimate of the tiles the frame's clips and layers ask Vello for: for each clip and layer encoded into a scene, the 16px tiles its device bounding box covers inside that scene's render target. See [Vello's tiles](#vellos-tiles) |
| Input | `hit_tests`, `hit_test_nodes_visited` | Hit tests run, and the nodes they visited |
| Input | `input_region_computes`, `input_region_nodes_visited`, `input_region_sends` | A window's input region (#2741): computations (only after its boxes or styles changed), the nodes they visited, and regions handed to the windowing system (only a changed one). `0` for a window left at `InputRegion::All` |
| Accessibility | `a11y_bounds_visits` | Elements an accessibility tree's hidden-and-bounds walk visited (#3672): those the damage path marked since the last update, and below them only what moved. `0` while no assistive technology listens |
| Accessibility | `a11y_ancestor_steps` | Ancestor answers an accessibility tree computed in an update (#3693): each node placed (its painted origin and transform) or checked for a hidden ancestor, once, from its parent's answer. A turn costs one per distinct node it derived or walked and their ancestors, not one per ancestor of each. `0` while no assistive technology listens |
| | `hit_extents_computed` | Subtree extents the hit tester computed so it can skip subtrees nowhere near the pointer. They are kept until the document or its layout changes, so a run of moves over a still document computes each one once. A scroll keeps them (a scroll container's extent is its own box), so a wheel notch after the first computes none, not one per row |
| | `scroll_probe_nodes_visited` | Nodes visited by the scroll probes: the scrollbar search a press runs before it resolves a click, and the wheel's fallback search for a scroll container under the pointer. Each is the hit test's own walk, so it visits what a hit test at the same point visits |
| Reactive | `effect_runs`, `signal_notifies` | Effect bodies run, and signal writes. A memo's internal marker (which passes a wake on to the memo's dependents) is **not** counted, nor is a recompute, nor is a dependent the equality cut-off skipped: `effect_runs` is the effect bodies that actually ran. A run is the document's that made the effect, a write the document's it was made under (#2798; see [`RINCH_PERF`](#rinch_perf)) |
| | `rerender_events_queued` | `ReRender` events queued to the desktop event loop. At most one is queued at a time — writes between two event-loop turns coalesce into it — so this counts turns that had something to resolve, not writes. One is the document's whose code sent it |
| Time (ns) | `time_style_ns`, `time_layout_ns` (`time_ifc_setup_ns`, `time_taffy_compute_ns`, `time_build_ifc_ns`), `time_paint_ns`, `time_present_ns` | Wall-clock time per phase, summed over the frame. Each phase *call* is timed, never each node; a phase can run several times a frame (every DOM insertion runs the two style phases), so this is a few clock reads per call |

Some limits on what these numbers mean:

- **The reactive counters are each document's, plus the work of nobody.**
  Each window's frames carry its own document's work (#2798). Work under no
  document goes on the frames of a thread's only window, or, with several, on
  the `[PERF] pass N` lines. DevTools prints no frames, so its work is nobody's:
  **while DevTools is visible, the main window's `effect_runs` and
  `signal_notifies` include its work** (the shell writes its frame-time and FPS
  signals on every redraw, and its panels re-run) when the main window is the
  app's only one. Close DevTools before reading the reactive counters. Two
  embedded contexts on one thread each count their own; the work of nobody
  is on neither while both live (`rinch_core::reactive::unattributed_reactive_counters`
  reads it, and `reactive_counters` the thread's total).
- **A frame repaints what its damage names, and nothing else.** The damage is
  the paint-dirty nodes (where each is now and where it was last painted),
  the rects of removed nodes, and the drag ghost's and inspect highlight's
  old and new rects. A box whose place in the paint order changed — it
  started or stopped being a stacking context (`opacity` crossing 1, a
  transform or filter starting or ending, `position: fixed`/`sticky`) or a
  positioned layer, or its `z-index` moved, by a restyle or by a transition
  or animation frame — names everything its subtree paints, since a
  `z-index` descendant that overflows it changes order against the boxes
  beside it. Such a frame repaints the **whole window** when the subtree
  cannot be measured: it holds more than 512 nodes, a `position: fixed` or
  `sticky` box, or an absolute box that escapes an `overflow` box at or
  under the one that flipped. A fade or a transform on a long list is
  therefore two full repaints (its first and last frame), where the frames
  between repaint the list's own rect. A change that reaches pixels without a `DomDocument`
  write must name its node (`NodeTree::mark_paint_dirty`) or call
  `RinchApp::mark_scene_dirty`, which is counted as `repaint_full_unattributed`.
- **The desktop GPU backend repaints the damage too** (#1718). While its UI
  texture holds the last frame it built, a frame encodes only what its damage
  reaches, renders that into a target reaching from the window's origin to
  the damage's far corner, and copies each damage rect into the UI texture;
  the counters are the software path's (`repaint_partial`, `repaint_none`,
  `repaint_full_<reason>`). A first frame, a resize, and composite layers
  coming or going (Vello then renders over another base colour) repaint in
  full. The embed overlay (`RinchOverlayRenderer`) does the same (#3933).
  `RinchContext::scene()`, the Android GPU path and DevTools still encode and
  render the whole scene each frame, counted as `repaint_full_gpu`.
- **The software-painter counters are the desktop and Android shells' only.**
  `TinySkiaPainter` counts into its own `SkiaPainterStats` (`stats()`,
  `take_stats()`), which the shell folds into the frame after each software
  paint. A test painting through `paint_document` directly reads the painter,
  not the document.
- **What the software painter keeps between frames.** The glyph-mask atlas,
  shared with every painter on the thread (the least recently drawn masks go
  past 32 MiB of accounted bytes or 512 font/size runs); a premultiplied
  copy of each translucent cached image; and a pool of up to 8 clip masks
  (1 byte per surface pixel each) and 8 layer pixmaps (4 bytes per pixel each —
  33 MB at 4K). The pool is trimmed after every software frame to the most any
  of the last 8 frames had open at once, so an app that idles right after a
  deeply nested frame keeps that frame's buffers until it paints again.
- **A screenshot is a frame.** The debug `screenshot` command paints, and that
  paint shows up in the counters like any other frame. The capture after it
  adds nothing: on the software backend it reads the frame just presented back,
  as the GPU backend always has, rather than painting a second time (#364).

## Vello's tiles

Vello allocates tiles over a clip's or layer's whole bounds, whatever it holds,
and its tile and ptcl buffers are fixed. A frame past them is dropped, and a
transparent window goes blank. A nearly empty window can get there from paint
mismanagement alone: Pimble's asked for 2.8M tiles at 3840x2128, where one
window's worth is 31,920. `vello_clip_tiles` puts a number on this in a test, or
in `perf_stats` on a running app, with no debug log in the Vello fork.

Each clip and layer encoded into a scene adds the tiles its device bounding box
touches, cut by the render target, rounding outward to 16px tiles as Vello does.
A partial frame's target ends at its damage's far corner. On a window with a
split surface the count also takes the inverse clip each time it opens, and the
scenes a slice keeps (`VelloPainter::clip_tiles` has the list); a slice is a
Vello render of its own, so the sum is the frame's cost and not one render's
load. A clip the painter elided as cutting nothing costs nothing.

It is **an estimate of clip and layer cost, not Vello's `bump.tile`**:

- Fills and glyph runs allocate tiles too, and are left out.
- Vello also cuts a clip by the bounds of the clips around it. This does not, so
  a clip nested in a smaller one reads high.
- A curved clip's bounds are its control points'.
- A drag ghost adds what its own painter counted, uncut by the target.

So do not compare it with Vello's buffer sizes as if it were the same number.
Use it to compare frames, and to pin a fixture.

It is `0` on a software frame, which has no tiles (its costs are `clip_mask_px`
and `layer_px`), and on a redraw of a cached scene, which encodes nothing. When a
frame is painted twice (something over a split surface reads its backdrop, or
the split memory cap refused a surface) only the pass that is rendered counts.

`crates/rinch-dom/tests/it/clip_damage_and_culling/window_tiles_tests.rs` pins the fixtures, with exact
numbers through a real `VelloPainter`.

## The committed baselines

`crates/rinch-dom/tests/it/perf_counter_baselines/` runs the paths that matter
for responsiveness on a 40-row list and asserts today's counter values:

- idle
- a colour-only hover, with and without a `display: contents` wrapper
- a colour-only class toggle
- an attribute no selector reads (nothing is cascaded)
- a container class a descendant rule depends on
- appending a row
- removing a row
- setting one text node's content
- a 1px resize, with and without `vw` rules
- a `transform` animation tick

`crates/rinch/src/app/tests/perf_stats_tests/` covers the counters only the shell
fills: the full-repaint reasons, the dirty region, hit testing, and the
reactive deltas. It also pins the pointer-move path: a warm move over a
500-row scroller runs one hit test that visits the four boxes under the pointer
and builds no stacking sequence, a move with no `onmousemove` handler anywhere
runs one hit test, and five drag moves queued before a frame lay out once.
A press shares its hit test the same way: a click on an editor toolbar button
runs one hit test for the press and one for the release
(`perf_regression_editor_tests::a_toolbar_bold_over_a_word`, #908).

Each scenario in `perf_counter_baselines/` asserts the **whole frame**:
every counter's exact value, with any counter the baseline does not list
expected to be zero. `perf_stats_tests/` is exact on the counters each test
names and does not check the rest of the frame. That catches a path
that got more expensive and, just as important, an increment that stopped
counting, which an upper bound alone would read as a saving. A test in the same
file checks that every counter rinch-dom owns fires on some path.

A performance fix is expected to change these numbers. Updating the baseline to
the new values is the proof that the fix worked; say in the PR which counters
moved and why. `PERF_BASELINE_PRINT=1` prints each scenario's frame in the
form the baseline is written in.

The file's `#[ignore]`d `perf_scenario_timings` prints wall-clock times for the
same scenarios, and `structural_timings_at_scale` times an append, a removal and
a toggle on 500 and 2000 rows, with and without a `display: contents` wrapper
per row. Run them in release:

```text
cargo test --release -p rinch-dom --test it -- perf_counter_baselines:: --ignored --nocapture
```

## The regression scenarios

Three more files hold scenarios under the same exact-count contract. They are
new files rather than new rows in the two above so that parallel performance
PRs do not collide in one file.

- `crates/rinch-dom/tests/it/perf_regression_scenarios.rs` has one scenario per
  **increment site** of every counter that has more than one site. `shape_paint`
  has three (a `<select>` label, an `<input>` value, and text with no cached
  layout — a constructed state since #904, when an `inline-flex` label stopped
  reaching it), `shape_atomic_inline` two and
  `pseudo_element_passes` two. `ellipsis_builds` is down to one site, an IFC
  root's: the text-leaf rebuild was deleted in #982 once #998 had closed the
  last route to it, and the file keeps a scenario pinning that a flex
  container's own text builds none (Chrome draws no "…" there). A per-counter check cannot see a deleted
  increment while a sibling site still fires; one document per site can.
- `crates/rinch/src/app/tests/perf_regression_tests/` drives a real `RinchApp` the
  way the desktop loop does (`AboutToWait`, then the paint the loop asked for):
  - idle: a plain page, a focused `<input>`, a paused animation, a running
    `Loader`, and a `Loader` in a closed `Drawer` (which idles: the drawer's
    closed rule pauses it, #912);
  - keyed `for` over 200 rows: move one row, insert one, remove one, and
    replace them all;
  - a wheel scroll over 500 rows;
  - ten queued `Drag::absolute` moves;
  - a theme toggle and a scale-factor change;
  - one frame per full-repaint reason: `first_frame`, `resize`,
    `unattributed`, `region_too_large`, `restyle`, `theme`, `invalidated` and
    `gpu`, plus `repaint_none`.
- `crates/rinch/src/app/tests/perf_regression_editor_tests.rs` covers a 30-paragraph
  editor: idle while focused, one caret blink, typing a character, ArrowRight,
  Enter, Backspace across a block boundary, and the toolbar's Bold.

Each scenario also asserts a **positive control**, a check that it did what its
name says (a repaint happened, a row moved, the document grew by one
character). Without it, an idle scenario whose app never mounted would pass as
a perfect idle.

Some of these scenarios do work they should not, and they pin it as it is. A
scenario like that says so in its doc comment and names the counter. A fix
then shows up as a baseline that falls.

## The baselines are the contract

Four files assert whole frames: `perf_counter_baselines/` and the three
regression-scenario files. Each checks every non-timing counter exactly, and
any counter the baseline does not list must be `0`. `perf_stats_tests/` is
exact only on the counters it names. Two counters are left out of the whole
frame: the `time_*` counters, which are wall-clock, and `rerender_events_queued`
in the shell scenarios, whose share from no document is folded in from a
process-wide atomic.
`queued_rerender_events_are_folded_into_the_frame` pins that counter on its
own, under a lock it shares with the one other test that writes the atomic.

**The numbers must not depend on the host's fonts.** A declared `line-height`
pins only the vertical axis. A width, a caret step or a repaint rect still
comes from the glyph advances of whatever font answered, so a scenario whose
numbers include horizontal text geometry sets its text in the bundled Inter:

- the shell scenarios build every app with `perf_expect::new_app`, which makes
  Inter the `sans-serif`, and set all text in `sans-serif`;
- the rinch-dom scenarios register Inter under their own family name.

Before this rule, the editor's ArrowRight repainted 608 px on one machine and
640 px on CI (Noto Sans against DejaVu Sans). Check a new scenario under a
second font set before you push: point `FONTCONFIG_FILE` at a config that maps
`sans-serif` to DejaVu Sans, and run it both ways. The two runs must print
identical frames.

**A pinned finding names its issue.** Some scenarios pin work that should not
happen (issues #904–#914). Each one's doc comment names its issue and says that
a fix must *lower* the number. A fall there is the fix proving itself, not an
increment that stopped counting.

This makes the baselines the performance contract for every change:

- **A PR that changes a baseline must explain it in its body.** For each
  scenario that moved, list the counters that moved, old and new, and why. The
  pull request template has a *Performance* section for this.
- **A counter that rose** is a path that got more expensive. Either fix it, or
  accept the cost and say why.
- **A counter that fell** is either a fix proving itself or an increment that
  stopped counting. The PR says which.
- **Never loosen an assertion to make it pass.** Do not turn an exact value
  into an upper bound, and do not remove a counter from a baseline. A value
  that honestly varies from run to run (the rotated `Loader`'s repainted area
  depends on the angle the clock lands on) gets a range with its derivation
  written next to it. Every other counter in that frame stays exact.

### Updating a baseline

When an assertion fails, it prints the frame it saw in the form the baseline is
written in, ready to paste:

```text
editor: type one character: the frame differs from its recorded baseline.
  taffy_root_computes: 1 (baseline 2)
  ...
Actual frame:
            (StyleResolves, 2),
            (ElementsCascaded, 2),
            ...
```

`PERF_BASELINE_PRINT=1` prints every scenario's frame, passing or not. Use
`--test-threads=1` so the frames do not interleave:

```text
PERF_BASELINE_PRINT=1 cargo test -p rinch-dom --test it -- perf_regression_scenarios:: --nocapture --test-threads=1
PERF_BASELINE_PRINT=1 cargo test -p rinch --lib perf_regression -- --nocapture --test-threads=1
PERF_BASELINE_PRINT=1 cargo test -p rinch-dom --test it -- perf_counter_baselines:: --nocapture
```

Run the shell scenarios with CI's feature set as well. The theme-toggle and
`gpu` scenarios compile only with `theme` and with `gpu-renderer` (which `gpu` implies) or `embed`:

```text
cargo test -p rinch --no-default-features --features desktop,embed,theme,clipboard,debug --lib perf_regression
```

### Reading a frame

The names are the ones `RINCH_PERF` prints and `perf_stats` returns. To find
out why a number moved, run the same interaction in a live app:

1. Call `perf_stats(reset: true)`.
2. Do the interaction.
3. Call `wait_frame()`, then `perf_stats()`.

Or set `RINCH_PERF=1` and read the one line each frame prints. Close DevTools
before you read the reactive counters (see the limits above).

## What a blurred `text-shadow` costs

A `text-shadow` with a blur radius is rasterised into a coverage mask, blurred
and filled once per shadowed block of text (#980) — once per line or per text
node where a shadow reaches back over earlier text, which a blur reaching into
the line above does (#1060). The masks are kept between
paints, so a repaint of shadowed text that has not changed, and is not cut by
the edge of the window, a clip or the damage, pays only the fill — a scroll
included, once each whole-pixel position a scroll can put each glyph at has
been drawn (a sub-pixel scroll changes a line's mask only where it moves a
glyph to another pixel). A shadow the window, a clip or the damage cuts is
rasterised again whenever that cut moves across it. The
`text_shadow_masks_rasterised` counter says how many a frame rasterised. The first
paint of a page of blurred shadows costs about twice what the same page with an
unblurred shadow does, and more the larger the blur and the display scale: the
mask is the text grown by one and a half blur radii on every side, in physical
pixels. On a build with no software rasteriser (`embed` without
`software-renderer`) a blurred shadow is drawn as up to 13 copies — fewer, or
none, for a shadow of more than 153 glyphs, decided by that shadow alone.

## CI regression job

Counters say *what* a frame did; they do not say how much it cost. The `Perf`
workflow (`.github/workflows/perf.yml`) covers cost. It counts the
**instructions** each hot path executes on a commit and on that commit's first
parent, and fails when one count grew by more than a threshold. It runs:

- on every **push to `main`**. Reviewed pull requests land on `develop`, and
  `main` is promoted to a tested `develop` commit (see `docs/internals/ci.md`),
  so a push to `main` is compared against the commit `main` was on before it
  (`github.event.before`): each promotion's range is measured once. A failure
  there is a red release check, fixed on `develop` or reverted; no label
  excuses it.
- on a pull request into `develop` only when it carries the **`perf`** label,
  to see the cost before merging. It then counts the merge commit GitHub builds
  for the PR against that commit's first parent, the tip of `develop` it was
  merged onto. Every run re-bases on `develop` as it is at that moment, so the
  Δ says what merging the PR would do now. Changes other PRs landed on
  `develop` are not counted against it.
- by hand (`workflow_dispatch`): a commit against its first parent, or against
  the `base` input.

Every other pull request reports the job as skipped.

It counts instructions and not time because a hosted runner's timings move with
whatever else shares the machine, while an instruction count moves only when
the code does. The counts come from Valgrind's Callgrind, driven by
[Gungraun](https://github.com/gungraun/gungraun) (the renamed `iai-callgrind`).
The benchmarks live in `crates/rinch-bench`:

| Benchmark | What one run measures |
|---|---|
| `dom::hover.list_500` | `:hover` on one row of a 500-row list (`display: contents` wrappers, an `inline-block` chip per row), then layout |
| `dom::class_toggle.list_500` | A colour-only class change on one row, then layout |
| `dom::append_row.list_500` / `remove_row` | Append or remove one row, then layout |
| `dom::resize_1px.list_500` | Layout at a viewport 1px wider |
| `dom::set_text_content.list_500` | `set_text_content` on one row's wrapped text, then layout |
| `dom::flex_label_hover.list_500` | A colour-only `:hover` on one of 500 `display: flex` rows whose text is a direct child (a flex item's text leaf), then layout and paint. Paint colours a leaf itself, so no compute runs (#904) |
| `dom::drawer_toggle.list_500_closed` | Open, then close, a closed `Drawer` holding 500 rows, with the theme's and the component library's stylesheets loaded; each re-cascades the whole subtree. The one benchmark that sees what a component-library selector costs (#935: a pseudo-element rule is matched without a bloom filter) |
| `dom::inset_move.list_500` | One drag step of an absolute panel beside the list: `set_styles` of `left`/`top` (the inset fast path), then layout |
| `dom::abs_badge_relayout.direct_500` / `icb_500` | One leaf restyled, then layout, in a scroller of 500 rows that each hold an absolutely positioned badge: a child of its own `position: relative` row (`direct`), or a box with no positioned ancestor (`icb`). Neither needs a size check after the compute, and the first is in none of the out-of-flow passes at all (#386) |
| `dom::abs_badge_scroll.direct_500` / `ancestor_500` | One scroll of that scroller with no layout. `ancestor` puts a static wrapper around each badge, so its row is a containing block Taffy does not know; the scroller is still between no badge and its containing block, so the scroll re-places nothing |
| `dom::full_paint.text_page_warm` | A full `TinySkiaPainter` paint of 40 wrapped paragraphs, with the glyph cache already warm |
| `dom::full_paint.closed_drawer_500` | A full `TinySkiaPainter` paint of the `drawer_toggle` page — 500 rows under a closed `Drawer`, the theme's and component library's stylesheets loaded — glyph cache warm. The drawer is `visibility: hidden` with nothing visible in it, so paint and the stacking collector skip it whole (#2137) |
| `dom::vello_paint.text_page` | The same page painted by the **Vello** painter (the GPU window's encoding walk, no GPU), on a frame opened for split GPU surfaces with none in it: the split-layer bookkeeping where it does nothing (#1865, #1894 review) |
| `dom::vello_paint.split_surface_140_boxes` | A 640×360 GPU surface split out of the scene, 70 boxes over it and 70 beside it: every draw after the split routed by its device bounds |
| `dom::full_paint.dashed_borders_500` / `dom::vello_paint.dashed_borders_500` | 500 small boxes with dashed and dotted borders (1px dashed, 2px square dots, 3px dashed, 5px round dots, a rounded 2px dashed), painted by `TinySkiaPainter` and encoded by the Vello painter: the dash layout of `paint/border_dashes/` and the fill it hands the painter (#2371, review of #2391) |
| `dom::full_paint.dashed_translucent_500` | 500 boxes whose dashed top and right sides meet solid bottom and left ones, all at alpha 0.5, painted by `TinySkiaPainter`: each border goes into one layer of its alpha (Blink's opacity group) so its corners do not darken twice (review of #2391) |
| `dom::shadow_paint.fields_40` | A full `TinySkiaPainter` paint of 40 input-like boxes, each with a 1px border, a 6px radius and a blurred `inset` shadow (#974: a blurred mask built and drawn per box) |
| `dom::text_shadow_paint.paragraphs_40` | The same 40 paragraphs with `text-shadow: 0 1px 4px rgba(0, 0, 0, 0.4)` on each, painted again: every blurred mask is served from the cache (#980) |
| `dom::text_shadow_paint.paragraphs_40_cold` | The same page restyled to a 4.01px blur first, so no mask is cached: every visible shadow is rasterised into a coverage mask, blurred and filled |
| `dom::text_shadow_paint.spans_30x12` / `coloured_30x12` / `count_30` | Warm paints of 30 lines whose text is many text nodes — 12 spans a `nowrap` line (all one colour, or in six highlighter colours), or `Count: <span>N</span> items…` — under `text-shadow: 0 1px 4px rgba(0, 0, 0, 0.4)`. Each line's paint order is decided per fragment (#1060), and all three keep the one-pass order, one mask a line: no later shadow there can change a pixel by more than the 2-level order tolerance. What they measure is the cost of that decision |
| `shell::pointer_move_warm.warm_x50` | 50 pointer moves inside one row of a 500-row scroller, each followed by `AboutToWait` |
| `shell::pointer_move_cold.cold` | The first move after a layout, which builds the hit-test cache |
| `shell::hover_frame.partial_repaint` | A move onto another row, then the frame: layout and a partial software repaint |
| `shell::keyed_for.reverse_200` | Reverse a keyed `for` of 200 rows, then the frame |
| `shell::memo_flush.selection_40` | Move the selection among 40 rows, each with a `Memo<bool>` and an effect: the signal write and its effect flush |
| `shell::branch_hide.rows_1000` | Hide an `if` branch holding a keyed `for` of 1,000 rows and a nested captured handle (issue #732: one walk detaches the handle and drops the ownership records, then the discard), then the frame |
| `editor::collab_keystroke.paragraphs_2000` | One keystroke in the middle of a collaborating 2,000-paragraph document, projected onto the CRDT (`CollabSession::record_local`): reads back the paragraph it changed and no other (#1229's first round read back all 2,000) |
| `editor::collab_table_keystroke.rows_100` / `rows_1000` | The same keystroke in a cell in the middle of a table of 100 or 1,000 rows of four cells. It is projected through that cell (#1241), so the two differ only by the scan for the changed row, a pointer compare per row; they used to read back and compare the whole table (9.2M and 93.4M instructions) |
| `editor::collab_table_integrate.rows_100` / `rows_1000` | A peer's keystroke in a cell of the same tables, integrated and applied to the editor (`CollabSession::integrate_incremental`, the history's map of it included). It is read back from that cell alone (#1241); it used to read the whole document back (7.67M and 76.8M instructions). What still grows with the table is pointer work in the model's own transaction, about 72 instructions a row |
| `editor::collab_table_keystroke_after_remote.rows_100` / `rows_1000` | My keystroke in a cell right after integrating a peer's keystroke in another cell of the table: the integrate carries the table's cell index, so it is the `collab_table_keystroke` cost (#1241; any remote change used to make it read the whole table again: 4.12M and 40.9M instructions) |
| `editor::collab_mapped.two_places_paragraphs_2000` / `replace_all_250` / `replace_all_1000` | One transaction recorded place by place (`CollabSession::record_local_mapped`, the path the editor records every transaction on, #1885): two places of the first of 2,000 paragraphs, and a replace-all at two places of every paragraph of 250 and of 1,000. The adapter's part of the replace-all grows with the document (#2526; it was (paragraphs × steps): 144 M and 2,196 M instructions, now 11.6 M and 70.8 M); what grows faster is yrs splitting text items (`BlockStore::split_block`'s vector insert) |

Each benchmark builds its fixture in a setup that Callgrind does not count. The
setup also runs the operation once where that warms a cache, so what is counted
is the second hover and not the first. All text is set in the bundled
`Inter-Regular.ttf`, so no scenario measures or draws through the host's
fonts. That does not make a count portable: `resize_1px` is 111.2M
instructions on the CI runner and 147.6M on a developer workstation, because
the toolchain, glibc's CPU-specific `memcpy` and the CPU all move it. Compare
two counts only when one machine produced both. The CI job runs base and head
on the same runner for this reason, and a local before/after is only
comparable with another local run.

### Reading the report

The job writes a table to its summary page and, on a pull request, to one
comment on the PR, which it edits in place on each push. A push to `main` has
the summary only. A row looks like this (the numbers are from a
deliberately slowed `update_hover`):

| Benchmark | base | head | Δ | |
|---|--:|--:|--:|---|
| `dom::hover.list_500` | 177,782 | 185,785 | +4.50% | ❌ regression |

The columns are Callgrind's `Ir`, instructions executed inside the measured
operation. Two runs of the same binary agree to within about **0.03%**. The
remaining noise comes from hash-table probing, whose seeds vary per process. So
any Δ larger than a fraction of a percent is the code.

The base run first uses the head's copy of `crates/rinch-bench`, so both sides
run the same scenarios and every Δ is the library alone. That copy does not
build on the base when the PR adds a benchmark that calls an API the same PR
introduces (#1036). The base then runs **its own** copy instead, restored with
its own `Cargo.lock` (`.github/scripts/perf_bench_base.sh`). Every benchmark
both copies define is still compared; one only the head defines shows as
`new`, and one only the base defines as `removed`. Above the table, the report
always says how many benchmarks were compared and names the ones that were
not.

Two copies of the sources are only comparable while the head's copy merely
**adds** to the base's: new functions, new `#[bench::…]` cases, new entries in
a group list. A PR that also edits an existing scenario could make it cheaper
and hide a real regression behind a small Δ. So in fallback mode
`.github/scripts/perf_bench_changes.py` looks for any line the head's copy
removes or rewrites, and any line it inserts inside an existing item (a new
statement in an existing setup). If it finds one, the job **fails** and the
report lists each edit with the function it is in; the
`perf-regression-accepted` label downgrades that to a warning, and the PR then
says what the scenario change was. The check is a text proxy, not a Rust
parser, and errs towards reporting an edit.

When neither copy runs, the outcome depends on whether the base has the crate
at all:

- **The base has no `crates/rinch-bench`.** The report shows the head alone and
  the job passes. No merge commit's first parent can lack the crate once it is
  on `main`, so this applies only to PRs based before then.
- **The base has the crate and neither copy ran.** The job fails. Usually one
  of the base's own benchmarks panics there. Otherwise, breaking the benchmarks
  would be a way past the check. The `perf-regression-accepted` label
  downgrades this failure to a warning, the same as a regression.

The scripts the job runs have a self-test against a fake `cargo`
(`python3 .github/scripts/test_perf_scripts.py`), which the job runs first.

If the head's own benchmarks do not build or run, the job fails. The PR comment
then says so, rather than keeping the previous run's table.

### The threshold and the escape hatch

The job fails when any benchmark's `Ir` grows by more than **3%**. Change the
threshold with the repository variable `PERF_REGRESSION_THRESHOLD`, a number of
percent.

A PR that makes a path more expensive on purpose can carry the
**`perf-regression-accepted`** label. The label is read only by a run on a
pull request, so it goes on the PR, together with `perf` so that the job
runs there before the merge. With the label, the regression is still
reported, as a warning, and the job passes. Adding or removing either label
runs the job again. A push to `main` has no such hatch. A run started by changing the PR's base branch to `develop` reads them too: that run
comes from `.github/workflows/base-changed.yml`, which calls `perf.yml`, and
its check is named `perf / instruction-counts`. A PR that changes only
`docs/**` and `*.md` files is skipped there too, label or not, as it is on its
own runs: its `instruction-counts` check reports as skipped, which passes. Say in the PR which benchmark moved and why, in the pull request
template's *Performance* section, the same way a counter-baseline update does
(see [The baselines are the contract](#the-baselines-are-the-contract)). The
two checks complement each other. The baselines are exact and say *which* work
a frame did, while the instruction counts say what that work *cost*. A change
can move one without the other.

The comment is posted by a separate `comment` job, which is the only job with
`pull-requests: write` and runs none of the PR's code. It updates the comment
that carries the `<!-- rinch-perf-bench -->` marker **and** is authored by
`github-actions[bot]`, so a human comment that quotes the marker is left alone.
A pull request from a fork gets a read-only token and cannot comment. For those
PRs the report is on the job's summary page only. A labelled PR or a push to
`main` that changes only `docs/**` or Markdown files does not run the job.

The cargo cache holds only dependency artifacts. A fresh checkout makes every
workspace crate look stale to cargo, so those rebuild on every run anyway. Only
a push (to `develop` or `main`) writes the cache, and only when its key misses. The key hashes
every `Cargo.lock` and `Cargo.toml`, the toolchain and the compiler environment.
Pull requests only read it.

Base and head are both compiled with the Rust version the **head's**
`rust-toolchain.toml` pins. A pull request that moves the pin therefore shows no
difference from the new compiler's code generation, and its dependency build is
cold. The job does not measure what a toolchain bump itself costs.

### Allocation is not what it costs in a real frame

glibc's `malloc` and `free` cost a different number of instructions depending
on what the heap already holds. Which blocks can merge and which bin a free
lands in depend on everything the process did before, and the order of a
setup's allocations follows `HashMap` iteration, which std seeds randomly.
Measured on `set_text_content`, identical runs gave 5.34M, 5.71M and 5.83M
instructions, and every instruction of the difference was inside `malloc.c`.

So the benchmark binary installs `rinch_bench::alloc::BenchAlloc`. Inside the
measured operation, every allocation bumps a pointer into a region reserved in
setup, and every free does nothing. Both cost the same few instructions each
time. Outside the operation, the system allocator handles everything. The cost:
an allocation counts as a few instructions instead of glibc's 50 to 150, so a
change that only adds allocations moves the count less than it moves a real
frame. The code that builds what it allocates is still counted in full.

### Running it locally

You need Valgrind and the Gungraun runner, at exactly the version of the
`gungraun` library in `Cargo.lock`:

```text
sudo apt-get install valgrind
cargo install gungraun-runner --version 0.19.4 --locked
cargo bench -p rinch-bench                      # all benchmarks, human-readable
cargo bench -p rinch-bench -- '*::hover::*'     # one benchmark (a glob over the module path)
```

Each run is compared with the previous run of the same benchmark on disk, so
running before and after a change prints the Δ directly. To reproduce the CI
table, save each side as JSON and compare the two files:

```text
cargo bench -p rinch-bench -- --output-format=json --callgrind-args=--cache-sim=no > before.jsonl
# ...make the change...
cargo bench -p rinch-bench -- --output-format=json --callgrind-args=--cache-sim=no > after.jsonl
python3 .github/scripts/perf_compare.py --base before.jsonl --head after.jsonl
```

Each benchmark leaves a Callgrind profile at
`target/gungraun/rinch-bench/hot_paths/<group>/<bench>/callgrind.*.out`.
`callgrind_annotate --inclusive=yes <file>` or KCachegrind shows where the
instructions went.

A full run takes about 40 seconds on a 24-core workstation with
`--parallel=4`. Valgrind runs code about 50 times slower than native, and the
benchmarks are sized for that: 500 rows where the operation touches one row,
200 where it touches every row.

### Measuring your own app under Valgrind

A rinch app runs under Callgrind and Memcheck (`valgrind --tool=callgrind
./my-app`). Until #3016 it did not: the font warm-up thread's first
`clock_gettime` went through rustix, which read the kernel's aux vector rather
than the one Valgrind gives the process and faulted on the host's vDSO. rinch
now builds rustix with `use-libc-auxv`; `docs/internals/platform.md` has the
mechanism. The warm-up thread (#2552) still runs, after the first frame, and
its font look-ups are in the counts; to leave them out of a measurement, build
the app with `App::font_warmup(FontWarmup::Off)`.
