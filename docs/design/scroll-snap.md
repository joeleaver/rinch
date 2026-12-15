# Scroll snapping on the desktop (#3630)

**Status:** design, implemented with #3630.
**Context:** rinch's Stylo fork parses `scroll-snap-type`, `scroll-snap-align`,
`scroll-snap-stop`, `scroll-padding` and `scroll-margin` (fork PR #2, rinch
#3629; `docs/internals/dependencies.md`, "Stylo Fork"). A scroll into view
already reads `scroll-padding` and `scroll-margin`
(`rinch/src/app/scroll_into_view.rs`), but nothing snaps: a carousel with
`scroll-snap-type: x mandatory` stops wherever the wheel leaves it. The web
backend gets snapping from the browser and needs nothing here.

What rinch should do is what Chrome does. Every number below was measured in
Chrome 159 (headless, Linux, `scrollTop` read back after each operation) on a
`300x200` scroller holding blocks `100, 150, 80, 300, 120, 100, 100` px tall
with `scroll-snap-align: start`, unless a line says otherwise. Their start
positions are `0, 100, 250, 330, 630, 750, 850`, and the scroll range is
`0..=750`. The fourth block (`330..630`) is taller than the scrollport.

## 1. The model (css-scroll-snap-1)

- **Snap container:** a scroll container whose `scroll-snap-type` is not
  `none`. Its axis is `x`, `y`, `both`, or `block` / `inline`, which are `y` /
  `x` in rinch's only writing mode (horizontal, top to bottom). `<html>`'s
  value belongs to the viewport, so the page scroller (`<body>`) takes it as it
  takes `scroll-padding` (`taffy_sync::root_element`); `<body>`'s own value
  counts only where `<body>` is a scroll container of its own.
- **Snapport:** the scrollport (the padding box) less the container's
  `scroll-padding`.
- **Snap areas:** the boxes inside the container whose nearest scroll
  container is it, and whose `scroll-snap-align` is not `none` on an axis it
  snaps. The walk stops at a nested scroll container (which is itself an area
  of the outer one) and at a `position: fixed` box, and skips `display: none`
  and `display: contents` (no box). An area is the box's border box where it is
  painted (a transform's bounding box), grown by its `scroll-margin`.
- **Snap positions:** per axis, the offset that puts the area's `start`,
  `end` or `center` on the snapport's. `start` and `end` follow the
  container's direction: in an `rtl` container `start` is the right edge
  (Chrome: `rtl`, `start` gives `0, -100, -200`). A position outside the
  scroll range is clamped into it.
- **Covering areas:** an area larger than the snapport on an axis is valid at
  every offset where it covers the snapport (§6.2), so content inside a tall
  section is never skipped. Chrome: `400 -> 400`, `500 -> 430`, `300 -> 330`.

Measured positions (`scrollTop = v`, read straight back):

| `scroll-snap-align` | `20` | `60` | `200` | `500` | `560` | `800` |
|---|---|---|---|---|---|---|
| `start` | 0 | 100 | 250 | 430 | 630 | 750 |
| `center` | 0 | 75 | 190 | 430 | 590 | 750 |
| `end` | 0 | 50 | 130 | 550 | 550 | 750 |
| `start`, `scroll-padding-top: 20px`, `scroll-margin-top: 10px` | 0 | 70 | 220 | (see below) | 600 | 750 |

**One Chrome quirk is not copied.** With `scroll-margin` on an area larger than
the snapport, Chrome's covering range is not the margin box's: its length is
the border box's less the snapport, anchored at the aligned edge
(`scroll-margin-top: 10px`: `450 -> 420`, where the margin box covers the
snapport up to `430`; `center` with `scroll-margin-top: 20px` gives a range
`330..410` that no single rule here reproduces). rinch uses the margin box, as
the spec says. Nothing else measured differs.

## 2. Choosing a position

Every snap is a choice among the positions of one container, given the
offset the scroll would have ended at (the **intended** position) and, for a
directional scroll, where it started (the **current** position). The choice is
made per axis. On each axis the candidates are the areas that are **visible on
the other axis** at the intended position (they overlap the snapport there):
in a `both` grid of `150x150` cells in a `200x200` scroller with areas on the
diagonal, `scrollTo(250, 0)` lands at `(150, 150)`, because the cell at
`x = 300` is not visible at `y = 0` and the cell at `y = 0` is not visible at
`x = 250`. All nine measured points of that grid follow this rule.

If the intended position lies in a covering area's range, it stands: no
snap on that axis. Otherwise the strategy decides:

| Strategy | Used for | Candidates | Pick | `proximity` snaps when |
|---|---|---|---|---|
| **End** | a programmatic scroll, a scroll into view, the end of a pixel-wheel, scrollbar-drag or drag-auto-scroll gesture, Home/End, a re-snap whose area is gone | all positions | nearest to intended | `|pick - intended| <= range` |
| **Wheel** | one notch of a line wheel | positions strictly ahead of current, in the scroll's direction | nearest to intended | `|pick - intended| <= range` |
| **Line key** | an arrow key | positions ahead of current, and covering ranges' edges ahead | nearest to current (the next one) | `|pick - current| <= range` |
| **Page key** | Page Up/Down, Space | positions ahead of current, and covering ranges' edges ahead | nearest to intended (ties: nearer current); then the first `scroll-snap-stop: always` area it would pass | `|pick - intended| <= range` |

`range` is a third of the snapport's size on that axis (`scroll-padding-top:
100px` on a 200 px scroller: 33 px snaps, 34 does not). With `mandatory` the
pick is taken whatever its distance; with no candidate at all nothing snaps.

The measurements behind the table:

- **End.** The positions table above; proximity `496 -> 430`, `497 -> 497`.
  `scrollBy(0, 60) -> 100`. A smooth `scrollTo({top: 60})` animates to `100`.
  `scrollIntoView` aligns as usual and then snaps from there (`block: end` on
  the third block aligns at `130`, which snaps to `100`, not to that block's
  own `250`). `scroll-snap-stop` is ignored (a pixel wheel of 300 from 0
  passes an `always` area at 200 and lands at 300).
- **Wheel** (`chrome.gpuBenchmarking.smoothScrollByXY`, a non-precise mouse
  wheel): `mandatory` notches go `0, 100, 250, 330, 374, 418, 630, 750`: from
  `418`, inside the tall block, the next notch leaves it for `630`, not for
  its edge at `430`. 15 px blocks, one 40 px notch from 0: `45` (nearest to
  `40`, not the first ahead at `15`, and past an `always` area at `30`).
  `proximity`: `0, 100, 140, 180, 250, 330, 374, 418, 458`.
- **Line key**: `ArrowDown` from 0 goes `0, 100, 250, 330, 370, 410, 430, 630`
  (inside the tall block it scrolls by lines and stops at its end edge);
  `ArrowUp` from 750 goes `750, 630, 430, 390, 350, 330, 250, 100`. 15 px blocks:
  one `ArrowDown` goes to `15`. `proximity`: `0, 40, 100, 140, 180, 220, 250,
  290` (from 40 the next position, 100, is 60 px away and snaps; from 180,
  250 is 70 away and does not). Blocks 144 px tall: `0, 40, 80, 144` (64 px
  from current, though 24 px past the intended 120).
- **Page key** (page = 87.5% of the scrollport, rinch's `PAGE_FRACTION` and
  Chrome's): `PageDown` from 0 goes `0, 100, 250, 425, 630, 750`; `PageUp`
  from 750 goes `750, 630, 430, 250, 100, 0`. `proximity` with 200 px blocks:
  from 1090 (intended 1265) to 1200, 65 px off; from 1095 to 1270. An `always`
  area at 200, `PageDown` from 100 (intended 275): `200`, not `300`.
- **Home / End** go to the edge as an End choice there; an `always` area is
  passed (`End` from 0 lands at the range's end).

## 3. When snapping happens

### Programmatic scrolls (rinch-dom)

A `scroll_top` / `scroll_left` / `scroll_to_with` write to a snap container is
snapped with **End** from the written offsets, in `RinchDocument::scroll_to_with`,
before the offset is stored (an instant write) or the request is queued (a
smooth one, which then animates straight to the snapped position, as Chrome's
does). So `scroll_top()` read right after the write answers the snapped
offset, as `scrollTop` does in a browser.

That needs the layout to be current. When the document owes a layout (dirty
nodes or styles), the write stores the offset it was given and marks the
container **owed an End snap**; the re-snap after the next layout (below)
makes the choice from the written offset, with the boxes where they now are.
A smooth write while a layout is owed is queued as given and the snap is
owed to the end of its animation (the settle below).

### A scroll into view (rinch app)

`scroll_into_view::scroll_one` works out each scroller's new offsets as
before (after layout); a snap container's are then snapped with **End**
before they are written or queued. `NodeHandle::scroll_to_fraction` goes the
same way, as the web backend's `scrollTop` write and `scrollIntoView` are
snapped by the browser.

### Gestures (rinch app)

- **A line-wheel notch** (`MouseWheelLines`, which glides): the target is
  chosen with **Wheel** from where the running glide is headed (or the offset)
  plus the notch, and the glide is retargeted there. A notch in a scroller
  whose glide is already headed for a snap position moves on from that
  position, so quick notches step through the positions as Chrome's do.
- **A key** (`keyboard_scroll`): **Line key** / **Page key** / an **End**
  choice at the edge, the same way, from where its glide is headed.
- **A pixel wheel** (`MouseWheel`: a trackpad, a high-resolution wheel), a
  **scrollbar drag**, a **drag's auto-scroll** and the **editor's paging**
  move the offset as they do now, and the container is **owed a settle**: an
  **End** snap from where the gesture left it, once it has ended. A scrollbar
  drag ends at the release. A pixel wheel has no end event (winit's phases do
  not reach `PlatformEvent::MouseWheel`), so its gesture is taken to have ended
  `WHEEL_SETTLE_MS` = 150 ms after its last event: a trackpad sends its events
  8 to 16 ms apart while the fingers move. A drag's auto-scroll is treated the
  same way.
- **The settle** runs on the frame clock (`tick_wheel_scroll`), once no glide
  runs on the container and its scrollbar is not held, and animates to the
  chosen position on the wheel's curve (Chrome's snap after a 40 px pixel
  scroll takes 200 ms, the wheel curve's duration for that distance). The shell
  wakes for a due settle through `RinchApp::animation_deadline`.

With smooth wheel scrolling off (`set_smooth_wheel_scroll(false)`) a gesture's
snap lands in one frame, as its scroll does. `scroll-snap-stop: always` is
honoured where Chrome honours it, by the **Page key** strategy only.

### After a layout: re-snapping (rinch-dom)

Each snap container keeps a **snap record**: the areas it was last snapped
to on each axis, and the offset that snap left it at. After every layout
(`clamp_scroll_offsets`, the full and the text-only path), a container still
at that offset (or at it clamped into a range that shrank) is **at rest**,
and is moved to where its areas now are: an area that is still a valid snap
area keeps it (a covering area keeps the offset while it still covers the
snapport), and one that is gone, or no longer aligned, is replaced by an
**End** choice from the current offset. A `proximity` container that was not
snapped is left alone. A container owed an End snap (a programmatic write
during a dirty layout) makes that choice now. A container not at rest is in
the middle of a gesture or a glide, which snaps it when it ends; the
re-snap leaves it alone.

A container seen for the first time (just laid out, or its
`scroll-snap-type` just set) has no record and is at rest: it snaps with
**End** from its offset, as Chrome snaps a page's initial position (a
container whose first area sits 15 px down starts at 15).

Chrome measured with `overflow-anchor: none` (rinch has no scroll anchoring,
and Chrome's anchoring moves the offset by itself): snapped to the third
block at 250, a 50 px block prepended moves it to 300, the first block grown
by 30 to 330; the third block removed, the choice from 330 is the tall
block's start, 330; turning `scroll-snap-type` on with the offset at 60
snaps it to the nearest position. The re-snap moves the offset at once, with
no glide, and queues `onscroll`, as layout's clamp does.

## 4. Cost

Nothing for a document with no snap container:

- `ComputedStyle` gains three small fields, converted from Stylo only where
  they are not their initial value.
- The snap containers are listed in `ScrollState::snap` as their style is
  assigned (`assign_shared_style`, one field test per assignment). The re-snap
  after layout returns at once when the list is empty. Entries whose node is
  gone or no longer snaps are dropped on the next pass.
- Gestures test the container's `scroll_snap_type`, a field read, before
  doing anything; the settle list is empty and costs one `is_empty` a frame.
- No perf counter baseline moves.

Inside a snap container a choice walks the container's subtree once (areas
are not cached): a carousel or a paged list of tens or hundreds of areas, done
at the end of a gesture or after a layout, not each frame.

## 5. Not done

- **Scroll anchoring** (`overflow-anchor`) is a separate feature rinch lacks;
  the re-snap rule above is Chrome's with anchoring off.
- **Touch gestures and flings** reach rinch as pixel wheels (Android's fling
  included) and snap at their end like one, not with Chrome's fling-aware
  strategy.
- **`scrollsnapchange` / `scrollsnapchanging` events** (css-scroll-snap-2)
  are not fired.
- **Writing modes**: `block` and `inline` map to `y` and `x`, rinch's only
  writing mode.

## 6. Web backend

`rinch-web` uses the browser's DOM, which snaps every scroll natively, the
programmatic ones included: no code. `NodeHandle::scroll_to_fraction` there
is a `scrollTop` write followed by `scrollIntoView`, both snapped by the
browser, which the desktop's End snap after the placed scroll matches.
