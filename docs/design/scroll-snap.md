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
snap on that axis. Otherwise the strategy decides. A covering area offers its
range's nearest edge as a candidate where the table says so (from `500`, End
picks the tall block's edge `430`, 70 px off, over `630`):

| Strategy | Used for | Candidates | Pick | `proximity` snaps when |
|---|---|---|---|---|
| **End** | a programmatic scroll, a scroll into view, the end of a pixel-wheel, scrollbar-drag or drag-auto-scroll gesture, Home/End, a re-snap whose area is gone | all positions, and covering ranges' edges | nearest to intended | `|pick - intended| <= range` |
| **Wheel** | one notch of a line wheel | positions strictly ahead of current, in the scroll's direction | nearest to intended | `|pick - intended| <= range` |
| **Line key** | an arrow key | positions strictly ahead of current, and covering ranges' edges ahead | nearest to current (the next one) | `|pick - current| <= range` |
| **Page key** | Page Up/Down, Space | positions strictly ahead of current, and covering ranges' edges ahead | nearest to intended (ties: nearer current); then the first `scroll-snap-stop: always` area it would pass | `|pick - intended| <= range` |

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
  `proximity`: `0, 100, 140, 180, 250, 330, 374, 418, 458`. The notches inside
  the tall block are 44 px where the others are 40: Chrome's notch there is
  not snapped and keeps its own distance. rinch's notch is `WHEEL_LINE_PX`
  (40), so rinch's sequence is `330, 370, 410, 630`; every snap decision is the
  same, and the tests pin rinch's sequence.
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
offset, as `scrollTop` does in a browser, whenever the layout is current.

That needs the layout to be current. When the document owes a layout (dirty
nodes or styles), the write stores the offset it was given and marks the
container **owed an End snap**; the re-snap after the next layout (below)
makes the choice from the written offset, with the boxes where they now are.
A smooth write while a layout is owed is queued as given and the snap is
owed to the end of its animation (the settle below). **This differs from a
browser**, which lays out on demand inside `scrollTop`: here `scroll_top()`
read between such a write and the next layout answers the written offset, and
`onscroll` fires twice (the write, then the snap). rinch-dom has no
synchronous layout to run there.

### A scroll into view (rinch app)

`scroll_into_view::scroll_one` works out each scroller's new offsets as
before (after layout); a snap container's are then snapped with **End**
before they are written or queued. `NodeHandle::scroll_to_fraction` goes the
same way, as the web backend's `scrollTop` write and `scrollIntoView` are
snapped by the browser.

### Gestures (rinch app)

- **A line wheel** (`MouseWheelLines`, which glides) over a snap container
  is counted in whole lines. The container keeps the lines it has been sent
  on each axis; an event that brings the count to one whole line or more is
  a **notch**: one target is chosen with **Wheel** from where the running
  glide is headed (or the offset) plus the whole lines counted (`trunc(count)
  * WHEEL_LINE_PX`), the glide is retargeted there, and the fraction left
  waits for the next event. One event is one choice, however many lines it
  carries: a Windows detent arrives as `LineDelta(0, 3.0)` (the system's
  three lines a notch), and a macOS accelerated wheel as several lines: each
  is one choice, as Chrome makes one choice for an event's whole delta, so a
  notch moves to the position nearest 120 px ahead, not three positions on. A notch in a
  scroller whose glide is already headed for a snap position moves on from
  that position, so quick notches step through the positions as Chrome's do.
  The fork reports a high-resolution wheel's detent as fractions of a line
  (Wayland's `value120 / 120`, X11's XInput2 valuator over its increment, a
  Windows delta under `WHEEL_DELTA`): 8 events of 0.125 lines are one notch,
  not 8 jumps, and not 8 pixel moves that settle back to where they started.
  The count is reset when the direction turns and when the container's
  settle or a key's snap is made. The fork's win32 backend sends a precision
  touchpad as fractional `LineDelta`s too (the `WM_MOUSEWHEEL` the system makes
  of it), so rinch takes the touchpad from DirectManipulation instead, as
  Chromium does (#3658, `shell/rinch_runtime/windows_touchpad.rs`): each window
  has a DirectManipulation viewport that takes a `PT_TOUCHPAD` contact at
  `DM_POINTERHITTEST`, and its content transform's changes are reported as
  `PixelDelta` wheels with `ScrollSource::Finger` (status `RUNNING`) or
  `Momentum` (`INERTIA`) and their phases, the same events a macOS trackpad
  gives. That code is written from Microsoft's documentation and Chromium's
  `direct_manipulation_helper_win.cc` and compile-checked only: no Windows
  machine runs rinch's tests.
- **A line wheel or key glide that stops short** (a `lock_scroll`, a write that
  replaces it, a scroller that shrank) records nothing where it stopped: its
  wait remembers the target on each axis, and if the offset is not there (within
  `max(0.5, 1 / scale)` px) once no glide runs, the container settles with
  **End** from where it is, as a pixel wheel's would.
- **A key** (`keyboard_scroll`): **Line key** / **Page key** / an **End**
  choice at the edge, the same way, from where its glide is headed.
- **A pixel wheel** (`MouseWheel`: a trackpad, a high-resolution wheel that
  reports pixels), a **scrollbar drag**, a **drag's auto-scroll** and the **editor's paging**
  move the offset as they do now, and the container is **owed a settle**: an
  **End** snap from where the gesture left it, once it has ended. A scrollbar
  drag ends at the release. A drag's auto-scroll ends when it stops scrolling
  (the drag ends, or the pointer leaves the edge zone).
- **The end of a pixel-wheel gesture** is decided per event, from what winit
  says about its source (`ScrollSource`) and phase (`TouchPhase`), never from a
  window's history:
  - A **finger** scroll (`ScrollSource::Finger`: Wayland's touchpad axis
    events, macOS's trackpad) runs from its `Started` (or its first `Moved`:
    on Wayland a finger scroll after a mouse wheel's events begins with no
    `Started`) to its `Ended`. A finger `Started` also stops a settle glide
    already running on the container, and cancels one that is due. At its `Ended` the settle is due after
    `MOMENTUM_GRACE_MS` = 100 ms (Chromium's gap between the two), because
    macOS follows a flick with a **momentum** cycle (`ScrollSource::Momentum`,
    its own `Started` ... `Ended`, arriving within a frame or two). A momentum
    `Started` cancels the due settle, and the momentum `Ended` makes it due at
    once. So a flick snaps once, where its coast ends, not at the finger's lift
    and again after.
  - **Any other** pixel scroll (`ScrollSource::Wheel`, such as a mouse with
    precise deltas on macOS, and `Unknown`: X11, whose XInput2 smooth scrolling
    has no phases, and Windows) has no end event, so its gesture is taken to
    have ended `WHEEL_SETTLE_MS` = 150 ms after its last event (a trackpad
    sends one every 8 to 16 ms while the fingers move). There a pause of over
    150 ms mid-gesture snaps, and the next movement goes on from the snapped
    offset.
  - A cycle whose `Ended` never comes (a lost event) is ended after
    `LOST_END_MS` = 500 ms with no event of it, Chromium's wheel latching
    timeout (`kDefaultMouseWheelLatchingTransaction`), the longest Chrome waits
    on a wheel scroll it was given no end for (#3658). For a momentum cycle
    this never snaps under the user. For a finger cycle it can: fingers
    resting on the pad send nothing, and after half a second of rest the
    container settles under them; their next movement is a new gesture (a
    finger event more than `LOST_END_MS` after the last one counts as a
    `Started`), which stops the settle glide and goes on from where it was.
    Before #3658 a lost finger `Ended` left the container busy until the next
    press or non-finger wheel. Three things end the fingers' gesture at once,
    without the timeout: a press, the next wheel event that is not a finger
    one, and the pointer leaving the window or the window losing focus (a
    swipe that runs off the window on Wayland sends its `Ended` to no one),
    which give the settle `MOMENTUM_GRACE_MS` for a coast.
  - A gesture event belongs to the wheel that follows it only: the shell sends
    `ScrollGesture` beside its `MouseWheel`, and when the wheel turns into no
    event (a phase-only event, a zero delta) the shell says so
    (`scroll_gesture_had_no_wheel`), so a later wheel of another device is not
    taken for a finger one.
- **A fling** (#3658) snaps where its coast is headed, not where it stops, as
  Chromium's `SnapFlingController` (`cc/input/snap_fling_controller.cc`) does.
  The momentum cycle's wheels are the coast: from the second one on, each
  delta is compared with the one before (`decay = |d| / |prev|`). Once the
  coast decays clearly (`decay < 0.96`), or has decayed for 3 events in a row,
  the coast's whole displacement is predicted as the sum of the geometric
  series, `d / (1 - min(decay, 0.99))`, and the container chooses with the
  **Page key** strategy (directional, nearest the predicted end, honouring
  `scroll-snap-stop`) from the offset plus that displacement, on each axis the
  coast moves. It glides there on Chromium's snap-fling curve
  (`snap_fling_curve.cc`: each 16 ms frame moves 0.92 of the one before, the
  frame count chosen so the series covers the distance, at most 5 s;
  `CurveKind::Fling`), and the coast's later wheels are dropped. A finger
  touch or a new momentum cycle stops it. A proximity container with nothing
  in reach of the predicted end lets the coast run on and settles at its end.
  Only macOS sends momentum cycles (and Windows through DirectManipulation):
  Wayland compositors run no coast, so a Wayland flick settles at the lift.

  The shell passes these on as a new `PlatformEvent::ScrollGesture { x, y,
  source, phase }`, sent beside the `MouseWheel` for finger and momentum
  events only (the enum is `#[non_exhaustive]`, so the variant is additive;
  `MouseWheel` itself is unchanged).
- **The settle** runs on the frame clock (`tick_wheel_scroll`), once no glide
  runs on the container and its scrollbar is not held, and animates to the
  chosen position on the wheel's curve (Chrome's snap after a 40 px pixel
  scroll takes 200 ms, the wheel curve's duration for that distance). The shell
  wakes for a due settle through `RinchApp::animation_deadline`, which answers
  the settle's due time before its early return for "no CSS animation running"
  and while animations are held for a hidden window; the embed redraw gate
  (`wheel_scroll_animating`) counts a settle glide as a scroll animation.

With smooth wheel scrolling off (`set_smooth_wheel_scroll(false)`) a gesture's
snap lands in one frame, as its scroll does. A settle follows that switch even
under a `lock_scroll` (#3658): the lock runs programmatic writes as instant or
not, by `set_smooth_programmatic_scroll`, but a settle is the end of the user's
own gesture, so its glide is exempt from the lock (`WheelAnimation::settle`)
and keeps the wheel's curve. `scroll-snap-stop: always` is
honoured where Chrome honours it, by the **Page key** strategy only.

### After a layout: re-snapping (rinch-dom)

Each snap container keeps a **snap record**: the areas it was last snapped
to on each axis, the offset that snap left it at (after `mark_scrolled` put it
on the device grid, so a fractional scale still compares equal), and a
**busy** mark. The app sets busy when a gesture or glide starts on the
container (a wheel, a key, a scrollbar press, a drag's auto-scroll, a smooth
scroll) and clears it when that gesture's snap is made, or found nothing to
snap to (a `proximity` container out of range), so rinch-dom knows without
seeing the app's animations.

After every layout (`clamp_scroll_offsets`, the full and the text-only path),
each snap container that is not busy is re-snapped:

- **At its recorded offset** (or at it clamped into a range that shrank: the
  re-snap clamps both axes itself, as `clamp_scroll_offsets` clamps only `y`),
  it follows its areas: an area that is still a valid snap area keeps it (a
  covering area keeps the offset while it still covers the snapport), and one
  that is gone, or no longer aligned, is replaced by an **End** choice from the
  current offset.
- **Anywhere else** (something moved the offset outside a gesture: layout's
  reset of a box shown again after `display: none`,
  `taffy_sync/animations.rs`; a host with no animator flushing a smooth
  request, `flush_smooth_scroll_requests`; a programmatic write while a layout
  was owed) it makes an **End** choice from where it is.
- A `proximity` container whose choice finds nothing in range is recorded as
  unsnapped at that offset, and left alone until it moves.

A busy container is in the middle of a gesture or a glide, which snaps it
when it ends; the re-snap leaves it alone.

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
  assigned (`assign_shared_style`, one field test per assignment), scroll
  containers only: `<html>`'s value goes to the page scroller through
  `RootScrollStyle`, which gains the snap type so that a change to it resyncs
  `<body>` (`BodyResync::Style`). The re-snap
  after layout returns at once when the list is empty. Entries whose node is
  gone or no longer snaps are dropped on the next pass.
- Gestures test the container's `scroll_snap_type`, a field read, before
  doing anything; the settle list is empty and costs one `is_empty` a frame.
- The snap events (§5) queue in `ScrollState::snap_events`, which the shell
  drains with the `onscroll` queue: one `is_empty` per drain. An event is
  queued only for a container with its handler (`data-onscrollsnapchange`,
  `data-onscrollsnapchanging`), so snap containers without handlers queue
  nothing and owe no layout for it; their records still follow. A gesture's
  heading is worked out only for a container with an `onscrollsnapchanging`
  handler; a rest names its areas already.
- No perf counter baseline moves.

Inside a snap container a choice walks the container's subtree once (areas
are not cached): a carousel or a paged list of tens or hundreds of areas, done
at the end of a gesture or after a layout, not each frame.

## 5. Events: `scrollsnapchanging` and `scrollsnapchange` (#3694)

css-scroll-snap-2's events, as Chrome 159 fires them (measured on this
note's fixture through Playwright): `onscrollsnapchanging` /
`onscrollsnapchange` in rsx, each with a `SnapEvent` whose
`snap_target_block` / `snap_target_inline` are the areas on the y and x axes
(`None` where nothing is snapped). Both fire at the snap container and do not
bubble; the page's fire at `document` in a browser, and at `<body>`, rinch's
page scroller, on both backends.

Each container's `SnapRecord` keeps what it last **reported** (the last
`change`), what it is **heading** for (the last `changing`, or the rest it
came to), and whether it is **fresh** (never snapped). rinch-dom
(`scroll_snap/events.rs`) queues the events; the shell
(`app/scroll_snap_events.rs`) fires them after layout, every `changing`, then
the `onscroll`s, then every `change`, Chrome's order for a write.

- **A rest** (a snapped write, a gesture's end, a re-snap after layout) names
  the areas the container is now snapped to: `changing` if they are not its
  heading, then `change` if they are not what it reported. So a write that
  snaps back to the same area (110 from 100) fires nothing, a covering area is
  named once however far it is scrolled inside, a layout that moves the area
  it rests on fires nothing, and one that removes or replaces it fires both.
- **A heading** is noted where a scroll's target is chosen up front, named by
  the End snap from that target, which is the target's own area when it is a
  snap position (a notch's or a key's glide, a fling, a settle, a smooth
  `scroll_to`), on the axes the scroll moves, and, for a gesture that moves the offset itself (a pixel
  wheel, a scrollbar drag, a drag's auto-scroll, paging), after each move,
  named by the End choice from where it is (Chrome: at 79 the heading is the
  area at 100, at 198 the one at 250). A pixel scroll there and back fires a
  `changing` each way and no `change`.
- **A first snap** (mount, `scroll-snap-type` turned on, shown after
  `display: none` on it or an ancestor, overflow back) fires `change` alone. `scroll-snap-type:
  none` on a box that still scrolls fires a `change` naming nothing (if it had
  reported anything); `display: none` or `overflow: visible` fires nothing,
  and the next snap is a first snap again.
- **`proximity`** out of reach of every area names `None` (Chrome: 210 in a
  300 px port with 400 px areas).

The web backend fires neither: the browser does, and `rinch-web`
(`event_delegation/scroll_snap.rs`) hands them to the handlers, mapping each
target to its rinch node (the nearest one rinch made). Firefox 160 has
neither event.

## 6. Not done

- **Scroll anchoring** (`overflow-anchor`) is a separate feature rinch lacks;
  the re-snap rule above is Chrome's with anchoring off.
- **Touch gestures** (a touchscreen, Android's fling) reach rinch as pixel
  wheels with no momentum source and snap at their end like one; a touchpad
  fling with a momentum cycle snaps where it is headed (§3).
- **Writing modes**: `block` and `inline` map to `y` and `x`, rinch's only
  writing mode.

## 7. Web backend

`rinch-web` uses the browser's DOM, which snaps every scroll natively, the
programmatic ones included: no code. `NodeHandle::scroll_to_fraction` there
is a `scrollTop` write followed by `scrollIntoView`, both snapped by the
browser, which the desktop's End snap after the placed scroll matches.
