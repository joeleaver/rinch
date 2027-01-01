# Drag and drop, pointer capture, title tooltips

Read this page when your task touches: DnD attributes, Drag builder, missed releases, right/middle press, file drop, the element wheel event (`onwheel`), title tooltips.

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## Drag and Drop

Rinch has two drag systems: **DOM drag attributes** for element-to-element DnD, and the **`Drag` builder** for pointer capture (sliders, panel dragging, resize handles).

> **Picking the right one:** if you want **continuous per-frame tracking** (slider value, panel position, timeline scrub), use **`Drag::absolute()` / `Drag::percent()`** from inside an `onclick` handler — that's the pointer-capture system. The HTML5-style `draggable: true` + `ondragstart` + `ondragend` attributes only fire at the **endpoints** of the drag; for per-frame events on that path use `data-ondragmove` (source) and `data-ondragover` (target).

### DOM Drag Attributes

Set these attributes on elements to participate in element-to-element drag-and-drop:

| Attribute | Fires on | When |
|-----------|----------|------|
| `data-ondragstart` | Source | Drag begins |
| `data-ondragmove` | Source | Pointer moves during drag |
| `data-ondragenter` | Target | Drag enters a drop target |
| `data-ondragover` | Target | Pointer moves over drop target (every coalesced move) |
| `data-ondragleave` | Target | Drag leaves a drop target |
| `data-ondrop` | Target | Drop on target |
| `data-ondragend` | Source | Drag finishes — dropped or cancelled |

A drag is **cancelled** — `data-ondragleave` on the target it is over, then
`data-ondragend` on the source, and no `data-ondrop` — by Escape, a
`PointerCancel`, and on desktop by a left press or a window blur while it is
still live, which prove its release was missed (#1028, see the Drag Builder
section).

**Input & activation — and the two backends do NOT agree.**
- **rinch-web** drives this suite from Pointer Events and branches on the pointer kind, so activation differs by input and touch does not hijack scrolling. **Mouse:** past `WEB_DRAG_THRESHOLD`, 5 CSS px. **Touch / pen:** a short **long-press** hold, `TOUCH_LONG_PRESS_MS` = 350ms, while the contact stays within `TOUCH_MOVE_SLOP`; moving before the hold completes is a scroll/pan and the drag is abandoned. That is the standard mobile reorder gesture, and it lives in `rinch-web/src/event_delegation/drag_machine.rs` and `web_drag.rs`.
- **Desktop has no such branch.** `app/pointer_move.rs` applies one flat `DRAG_THRESHOLD` (5px, `app/drag_state.rs`) to every pointer alike — the shell folds touch into a plain left-click and discards winit's device kind. Desktop's own touch translation is a *different* machine (`shell/touch_gesture/`, constants in `tuning.rs`): a finger that moves past `SCROLL_THRESHOLD` becomes a **scroll** and emits `PointerCancel` first, a finger that lifts while still is a **tap**, and one held past `LONG_PRESS_TIMEOUT` (**500ms**, not 350) becomes a **context menu** — a right-button press/release. So the mobile reorder gesture described above is a web behaviour; do not assume a touch drag of this suite behaves the same way on desktop, and treat its reachability there as unestablished rather than as working.
- **A press that never becomes a drag clicks on release** (both backends; rinch-web since #2133), the element of "What a click at the release clicks" below. So a `data-rid` on a descendant of the draggable runs (a `Tree` row's chevron, a card inside a `SortableItem`) and only that one, as on any other press. The focus and the caret do not wait for it ("The press settles the focus", same section). Before #2133 rinch-web walked up from the draggable, so the row's handler ran instead of the child's. Pinned by `rinch-web/tests/it/pointer/draggable_child_click_2133.rs`.
- **An inline draggable in a paragraph drags** (desktop, #2233). An IFC's text is hit as its root (its text nodes stretch over the line box and are skipped), so the left `MouseDown` arm starts `find_draggable`'s walk where the click walk starts, at `hit_testing::event_target_at` (the text node under the glyphs, or the nearest element above it that takes pointer events), not at the hit. A `<span draggable>` or `<a draggable>` pressed on its text starts its drag, a `pointer-events: none` one does not, and a `draggable` link in selectable text drags rather than selecting, all as Chrome 156 does. A link without `draggable` still selects on a drag (#2229; Chrome would drag its URL). The `data-onmousedown` and `data-oncontextmenu` walks start at the inline element too (#2648, `RinchApp::shared_target`). Pins: `app/tests/inline_draggable_2233_tests.rs`.
- **An inline drop target in a paragraph takes the drop** (desktop, #2246). `track_drag_pointer` starts `find_drop_target`'s walk at `RinchApp::shared_event_target` (the click walk's start) rather than at the hit, so `data-ondragenter`/`data-ondragover`/`data-ondrop` on an inline `<span>` hear an element dragged over its text; the OS file-drag arms (`FileHoverEnter`/`FileDragMoved` for `data-onfiledragenter`/`leave`, `FileDropped` for `data-onfiledrop`/`data-ondropfiles`) start there too. A `pointer-events: none` inline passes the drop to the block around it, as Chrome's `elementFromPoint` does. A render surface under a drag is still found from the hit (its node is never an inline's text). Pins: `app/tests/inline_drop_target_2246_tests.rs`.
- **A `draggable="true"` element is `user-select: none`** (desktop, #2247), a UA rule `[draggable="true" i] { user-select: none }` as Chrome 158 computes it (`draggable=""`, `"false"`, `"auto"` stay selectable; an author `user-select` on the element wins). A selection across selectable text leaves a draggable inline's text out of the highlight and the copy. rinch-web gets this from the browser. Pins: `app/tests/draggable_user_select_2247_tests.rs`.

**A touch `data-rid` click waits for the release where the finger could pan** (rinch-web, #1582, #1588): a touch or pen press dispatches on `pointerup`, and is dropped by a move past the slop or a `pointercancel`, when the element or an ancestor scrolls **or the page does** (`has_scrollable_ancestor` asks the scrolling element under the viewport's `overflow`, `<html>`'s or the propagated `<body>`'s; `<html>` itself computes `visible`) — unless `touch-action: none` sits on the element or between it and that scroller, where the click stays on the press so a handler can arm a `Drag` (`Slider`, `ColorPicker`'s areas, `FloatingPanel`'s header and resize handle carry it; a control that drags needs it). A `Drag` armed by a deferred click is ended at the release. The deferred `pointerdown` is `preventDefault`ed like the eager one (not for a form control, which the browser focuses), or Chrome sends a compatibility `mousedown` after the tap to whatever the handler put under the finger, which blurred a `Modal`'s field. Real touches are pinned by `rinch-web/tests/real_touch_1582_1588.rs` through `tests/support/run_real_keys.sh` (CDP `Input.dispatchTouchEvent`); synthetic ones by `touch_deferral_1582_1588.rs`.

Because there's no built-in drag ghost (the app renders its own from `data-ondragmove`), **set `pointer-events: none` on your ghost element** — on touch the drop target is resolved via `elementFromPoint`, so a ghost under the finger would otherwise intercept the hit and drops would silently fail.

**A drag auto-scrolls the container it is near the edge of** (both backends), **on each axis on its own** (#2091). While the drag is active and its pointer is within `DRAG_AUTO_SCROLL_EDGE` (32px; a third of the box for one shorter than 96px) of the top or bottom of a scroll container under it, that container scrolls vertically, and within that band of the left or right edge of a container that overflows horizontally, that one scrolls horizontally — a column's list and the board row around it in the same frame, with the pointer in a corner of both. Each scrolls at up to `DRAG_AUTO_SCROLL_MAX_SPEED` (1200 px/s) on the edge, falling off with the square of the distance into the band (`rinch_core::events::drag_auto_scroll_velocity`, one curve for both). It keeps scrolling while the pointer rests there, a frame at a time: desktop from the `AboutToWait` frame clock (`RinchApp::tick_drag_auto_scroll`, which asks for the next frame while it is in a band), rinch-web from `requestAnimationFrame` (a loop that a move of an active drag starts and that stops itself out of every band and on the drag's end). The container, per axis, is the nearest ancestor of what is under the pointer (or the body / scrolling element) that overflows on that axis (computed `overflow-y` / `overflow-x` on the web), has the pointer in a band on that axis and can still move toward that edge, so a list at its end lets the page around it take over — "its end" is where a write moves the offset no further (a right-to-left container's web `scrollLeft` runs `-range..0`): on desktop the range's end on the device pixel grid (#1543), so at 125% a range ending off the grid is at its end when the offset cannot move any further, and the clock rests there; on the web a frame whose `scrollTop` / `scrollLeft` write moves nothing marks that container at its end in that direction (`AxisLoop::stuck`, one per axis with its own sub-pixel remainder; a pointer move clears both), because `scrollHeight` and `clientHeight` are rounded and at DPR 1.5 a 200.4px list stops at 599.33 where they say 600 (CI runs `drag_auto_scroll` and `review2_1592` a second time in Chrome at `--force-device-scale-factor=1.5`). While a `lock_scroll` overlay holds the page, the page and every container outside the overlay's root are skipped on both backends, as desktop's `NodeTree::scroll_locked_out` decides (`data-scroll-lock-exempt` included); rinch-web records the locking roots for this (`web_document::scroll_locked_out`), since a `scrollTop` write ignores `<html>`'s `overflow: hidden`. For the same reason the web never scrolls the page on an axis the viewport's overflow hides (`<html>`'s computed `overflow-x`/`-y`, or `<body>`'s when `<html>` is `visible`: `hidden` or `clip`), as desktop asks `scrolls_x`/`scrolls_y` (#2093 review; a page hiding its sideways overflow slid during any drag near the window's edge). The web lock is page-wide, so with two islands on one page an overlay open in one locks out the other's lists as well, where desktop's lock is per document. Closing the overlay during a drag scrolls a list under the still pointer from the next frame on both backends (rinch-web restarts its loop from the unlock). Bands are measured on the part of the box inside the viewport, not on the part an outer scroller clips: a scroller partly scrolled out of another keeps its band at its own hidden edge. A drag frame whose pointer is in no band costs no hit test on desktop: the tick reuses the hit the drag's last resolve (or the tick's own last fresh hit test) made while the hit cache's generation and the pointer are unchanged and nothing animates. A drag whose release went missing scrolls while its pointer rests in a band until it is ended — on desktop by the missed-release heal (the next left press or a window blur cancels it, #381/#1028), on the web by its next move reporting no button. After a frame that scrolled, the drag is resolved again at the still pointer, so the drop target scrolled under it hears `data-ondragenter`/`data-ondragover` (and each container that moved its `data-onscroll`, once, with both offsets). The wheel and the auto-scroll share the scroll writes, one per axis (`RinchApp::scroll_vertically_by`, `RinchApp::scroll_horizontally_by`). Pins: `rinch/src/app/tests/drag_auto_scroll_tests.rs`, `rinch-web/tests/it/drag_auto_scroll.rs`; both axes: `rinch/src/app/tests/sortable_2091_tests/auto_scroll.rs`, `rinch-web/tests/it/pointer/sortable_2091.rs`.

Handlers can read `get_click_context()` for cursor position and element bounds. Use `DragContext<T>` to pass typed data between source and target:

```rust
let drag = DragContext::<MyItem>::new();

// In source's ondragstart:
drag.set(item.clone());

// In target's ondrop:
if let Some(item) = drag.take() {
    target_list.update(|list| list.push(item));
}
```

### Sortable lists (#2091)

`rinch-components/src/sortable.rs` (`SortableList`, `SortableItem`,
`SortableHandle`; design record `docs/design/sortable.md`, guide
`guide/sortable.md`) is built on the DOM drag suite above, as `Tree`'s drag
(#1589) is, and on element key handlers. It adds **no handler attribute
kind**: items carry `draggable` (unless `handle` or `disabled`),
`data-ondragstart`, `data-ondragmove`, `data-ondragend`, `data-ondragover`,
`data-ondragleave`, `data-ondrop` and `data-onkeydown`; lists carry the three
target ones; `SortableHandle` carries only `draggable="true"` (the runtime's
`data-ondragstart` walk up from the draggable node finds the item's).
`data-sortable-key` names an item, `data-sortable-list` a list's
registration token (a thread-local map of token → config, removed by the
list's scope cleanup; a re-render issues a new one), `data-sortable-group` its
group.

- **One drag per thread** (`ACTIVE`): group, carried keys, document, the
  source list's config (held by `Rc` for its `ondropchange`), the offer, and
  for a keyboard lift its list **by id** and slot. Offers and lifts name their
  list by `(group, id, document)` and look it up again at every use
  (`list_by_id`), so they survive a re-render of any list (#2093 review).
- **The end is the runtime's** (#2093 review). A co-edited board re-renders a
  lane under a drag; the dragged item's node goes, and with it the handlers the
  runtime sends `data-ondragend` to. Both backends now call
  `rinch_core::notify_element_drag_ended()` at the end of every element drag
  (desktop `end_active_dnd`, web `finish_active_drag`); the component listens
  through `on_element_drag_end` and ends a pointer drag there. A re-rendered
  carried item is picked up at its render (`adopt`): dimmed or ringed, and, for
  the lifted one, made the lift's source with a new focus-leave entry and the
  focus.
- **Target resolution.** The runtime sends `data-ondragover` to the nearest
  `data-ondrop`, whatever its group. `resolve_target` walks up from the
  handler's node: an item is remembered, a list of another group (or a
  disabled one) forgets it, and the first list of the dragged group answers —
  unless a carried item of that group is further up: a list inside a carried
  item is its own, and the outer list answers over the carried item (no-op).
  The keyboard's `neighbour` leaves such lists out too. The slot is the count
  of non-carried items before the remembered item, plus one past its middle
  along the list's axis (its box from the click context when it is the
  handler's node, else `NodeHandle::bounding_rect`; without a box, past it
  when the carried items come before it); over the list itself, the count of
  non-carried items whose middle the pointer is past (the end without boxes).
- **Offers** (`offer_slot`): a slot that would leave the list unchanged
  (`is_no_op`) withdraws; the same slot drawn on the same node is not
  re-judged; otherwise the target list's `judge` runs (untracked) and the
  caret is drawn as classes on the item after which (or, at slot 0, before
  which) it lands, or on an empty list. Each item and list has a hidden
  `rinch-sortable__reason` child (inline `position: absolute; display: none`);
  a refusal's reason is written into the one beside the caret and shown with
  an inline `display: block`.
- **The drop settles** (`settle`, both paths): the target list found again by
  id, the slot again by the offer's `after` key (0 without one), the place
  recomputed (`before`, `index`) and judged again; nothing is delivered when
  the `after` item is gone, the place became a no-op, or the verdict changed.
- **Leave/over ordering**, as in `Tree`: a `data-ondragleave` only marks the
  offer pending; the next target's over replaces it, and the source's
  `data-ondragmove` (which follows every move's targets) withdraws it if
  nothing did. With the source re-rendered away (`source_gone`) that move never
  comes, so a leave then withdraws at once. A release under a still pointer
  whose target node a re-render replaced since the last move drops nothing
  (desktop drops on `ActiveDrag::over_target`, the web on the element it last
  resolved); the next move resolves the new node.
- **Keyboard.** The item's `onkeydown` acts only for a key sent to the item
  itself: `KeyEventData::target` (new in #2093's review: the focused node on
  desktop, `event.target`'s node on the web, set on the keys offered to element
  handlers), else `active_element`. The keys are the list's `lift_keys` (Space
  and Enter by default). Escape is answered there, not by a dismiss-stack
  entry: element handlers run before the dismiss stack, so it still beats an
  enclosing `Modal`, and it works where only `data-*` handlers reach a guest. A
  `push_widget_key_handler` entry (taking no key) cancels on focus leave: when
  the focus is on another element, when a press on plain content or blank space
  left nothing focused (`unfocused_press`, #3996), or when the window loses the
  keyboard. A focus that fell without a press (the lifted node re-rendered away)
  is not a leave; a card still there then gets the focus back. Moves between lists pick the nearest
  list of the group in the arrow's direction by `bounding_rect` centres
  (document order without boxes, `doc_path`). After a keyboard drop the item
  is focused once the list it was dropped in shows the drop applied
  (`sortable/landing.rs`: the list's key order at the drop and the order the
  drop asks for, every carried key in place, compared on the keys in common;
  an order that is neither is the app applying it its own way and ends the
  request on the item). A new node in the applied order is taken when its list
  sees it (`see_items`, which works without timers); anything else waits for
  an **unowned** `set_timeout(0)` check once the tree has settled (a parked
  callback of a disposed owner is dropped, and the keydown's owner is usually
  the item the re-render disposes). The request is forgotten at the next drag,
  when the focus moves from the lifted item to another element, and when no
  list it names is left. The focus falling to the document (no element,
  `<body>`, the root) decides nothing at once: rinch-web blurs a focused node
  before it removes or moves it (`release_focus_within`), so the browser's
  `focusout` arrives with the lifted item still connected and nothing redrawn
  yet, while desktop lets the focus go after the detach. The leave entry marks
  the request (`FocusRequest::fell`) and schedules the settled check. The
  check reads the fall first: if the lifted item is still connected with the
  focus still on the document, it ends the request (a click on blank space)
  unless the node it would claim is the lifted item itself (a keyed move after
  the web's blur), so a redraw by position applied in the same turn as the
  click, which gives the key to another node, does not take the focus back.
  For the same reason a list seeing a new node of the key while the fall is
  marked and the lifted item still drawn leaves it to the check
  (`take_request_for`). With no timer backend (`rinch_core::timers_fire()` is
  `false`: wasm32 with none installed) no check comes, so the leave entry
  decides at once, as before the check existed: the request ends if the lifted
  item is still connected. A web redraw that removes or moves the focused item
  blurs it while connected, so on such a host that redraw ends the request
  too. A key drawn twice is
  one key to the landing rule (`moved` keeps one copy), so the request ends on
  its first node (`Order::Other`) once anything moves. The order checks are
  linear: `Landing` holds its key sets, and a check builds one for the list.
- **Announcements** go to the source list's live region as drawn now
  (`aria-live="assertive"`, `aria-atomic="true"`, inline-hidden); a sentence
  equal to the region's current text gets a trailing no-break space, so a
  repeat is heard.
- **`data-drag-ghost="false"`** on a list (on each item before #2154; an item
  is drawn before its list and cannot know the list's `preview`): desktop's
  `activate_drag` hides the built-in ghost when the source or an ancestor
  carries it — an attribute a host applying a guest's DOM reads like any
  other, where the guest's `suppress_drag_ghost()` reaches nothing that
  paints. A `SortPreview::Snapshot` list omits it and does not suppress.
- **Presentation options (#2154).** `preview` / `source` are read from the
  source list's config (held in `Active.from`), `indicator` from the target
  list's. The preview is built at `begin` in a `RenderScope::new(doc, body)`
  (`ListConfig.doc` / `.body` from the list's render scope; rinch-web's body
  is the mount root): a `.rinch-sortable__ghost` wrapper holding a copy
  (`copy_tree`: `attribute_list` + `node_type` + `text_content`, dropping
  `data-on*`, `id`, `tabindex`, `draggable`, `data-sortable-*`) or the app's
  element. It is placed by inline custom properties
  (`--rinch-sortable-ghost-x/-y` = pointer − grab point) from every
  `data-ondragmove` and `data-ondragover` (`follow_pointer`), and discarded,
  its scope disposed, in `end_active`. Between the wrapper and the preview's
  body sit `display: contents` stand-ins (`mirror`: tag, classes minus the
  drag's own state classes, attributes and inline style, plus `display:
  contents`) for every element from below `<body>` down to the item's list
  (and, for `Custom`, the item), so the cascade reaches the body as it
  reaches the item: inherited values, descendant selectors, a class setting a
  `--rinch-sortable-ghost-*` property on the list, an ancestor or the item.
  Chosen over copying resolved values onto the preview: no backend-specific
  computed-style query, and selectors (not only inherited values) apply. The
  body is placed `position: fixed` by the wrapper's
  `--rinch-sortable-ghost-x/-y`, sized at the item's **layout** size
  (`DomLayout::layout_size`: Taffy's box, the web's `offsetWidth`) and
  scaled by `--rinch-sortable-ghost-fit` = painted / layout (a scaled
  ancestor), placed by its centre (`Active.ghost_fix`). A copy drops the
  placement declarations of the item's inline style (`PLACEMENT`). `Custom`
  runs under `scope.push_owner()`, so what it makes is disposed with it.
  The wrapper is one node per document (`GHOST_WRAPPERS`), detached between
  drags; at the end its children are taken with `set_inner_html("")`, the
  verb both backends free a subtree on — desktop's `discard` keeps slab
  entries (#723), which leaked 7 nodes a drag. Copies drop handler,
  identity, focus and runtime attributes (`copied_attribute`: `data-on*`,
  `data-pm-*`, `data-rinch-*`, `data-viewport*`, `data-trap-focus`,
  `data-render-surface`, `contenteditable`, …), keeping other `data-`
  attributes as style hooks.
  In the source's own list (not collapsing), a gap is `reordered()`: each
  item's offset is its position packed in the drop's order less its position
  packed as it is, from the items' **current layout sizes** (`layout_size`,
  their own units, so a scaled ancestor is right) and the spacing measured at
  `begin`; an item added or removed mid-drag is laid out with the rest. The
  items between the place and the source make room and the source is drawn
  at the place. A leave that withdrew the place (a re-rendered source
  withdraws at once) followed by an over onto the source drawn there takes
  the place back and draws it again (`Active.left_over`, cleared each move) —
  only when that node was drawn away from home when the place was withdrawn
  (`Active.left_moved`): a source a co-edit drew afresh at home is over its
  own place. Over the moved
  source the offer stays (`drag_over` returns early),
  and a `data-ondragmove` with no `data-ondragover` while the pointer is over
  the source (the runtime offers no drop on the dragged element itself) does
  not withdraw. The grab point comes from
  `data-ondragstart`'s click context, which **both runtimes now set to the
  press point and the source's box** (desktop: `mousedown_pos` and
  `painted_element_box`; rinch-web: `WebDragState::start_x/y`,
  `dispatch_drag_with_bounds`). The gap and the collapse are `reflow()`:
  after every `set_offer` (and at `begin`) it works out a shift per item —
  `+extent` for the target list's rest items from the slot on, when the offer
  is accepted and that list's indicator has a gap; `-extent·n` for an item
  with n collapsed carried items before it in the source list; over the
  source's own (no-op) place a collapsed list opens the gap there — and
  writes only the changed ones as `--rinch-sortable-shift-x/-y` with the
  `--shifted` class; an item that stops shifting goes to `0px` and keeps the
  class, so the way back transitions too. The extent is the carried items'
  boxes plus the list's spacing (pressed item to its neighbour), measured at
  `begin` before anything moves. The transition is on `.rinch-sortable--reflowing`
  lists only, and `end_active` takes the classes and the properties off in
  the same pass as the drop's re-render, so nothing slides from a stale
  offset. **Hit-testing uses painted boxes**, transforms included (the only
  boxes either backend gives); the midpoint rule is stable under the shifts
  because opening a gap before an item moves its midpoint away from the
  pointer (pinned by a sweep in `sortable_2154_tests`). `Active.over` is the
  place under the pointer, no-op included. **Which way a list runs** has one
  answer, `axis_box::runs_forward` (#3084): the computed `flex-direction` and
  `direction` of what lays the items out (the nearest element holding the
  first two; `display: contents` wrappers are looked through). Never the
  items' boxes: on desktop those are as of the last layout, and items a
  co-edit swapped since read as a backward list. An element not styled yet
  answers as the nearest styled one above it. Not seen: `flex-wrap:
  wrap-reverse` across the lines, `order`, floats, vertical writing modes.
  Shifts and the slot are counted along it, the pointer's
  before/after and the arrows are read along it, and a backward list's caret
  takes `--drop-reversed`; a pointer drag starts over its home
  place, and a `data-ondragmove` with no `data-ondragover` since the last one
  (`Active.hovered`) withdraws it — a drag that leaves its list before any
  target was entered has no leave to hear. `sortable_drag()` /
  `sortable_drag_pointer()` are leaked thread signals (`live_signal` makes a
  new one when the runtime freed the old), set with `set_if_changed` from
  `publish()`.

Pins: `rinch/src/app/tests/sortable_2091_tests.rs` (the real event path; a module
driven by dispatching the handler attributes alone; `review_2093`;
`nested_same_group`), `rinch-components/tests/it/sortable_2093.rs` (a mock
document with no boxes, no runtime), `rinch-web/tests/it/pointer/sortable_2091.rs`;
presentation: `rinch/src/app/tests/sortable_2154_tests.rs`, `rinch-web/tests/it/pointer/sortable_2154.rs`.

### Pointer Capture Drag (Drag Builder)

For tracking mouse movement from a click handler until mouseup (sliders, panels, resize):

```rust
// Absolute pixel coordinates (panel dragging)
let ctx = get_click_context();
let offset_x = ctx.mouse_x - panel_x.get();
Drag::absolute()
    .on_move(move |x, y| panel_x.set(x - offset_x))
    .on_end(move |x, y| save_position(x, y))
    .on_cancel(move |_x, _y| restore_position())  // teardown; on_end does NOT fire
    .start();

// Percentage 0.0–1.0 (sliders) — reads element bounds from ClickContext automatically
Drag::percent()
    .on_move(move |px, _| slider_value.set(px * 100.0))
    .start();

// Cancel: fires on_cancel (with the last on_move coords) but NOT on_end —
// a cancelled drag must not commit. The web backend calls this on pointercancel
// (touch-scroll takeover, system gesture, pointer-capture loss).
Drag::cancel();

// Check if active
Drag::is_active();
```

**Pointer moves are coalesced, and a drag lays out once per frame.** The
desktop shell keeps only the newest `PointerMoved` winit reports and hands it
to the app before the next other event (so a press is judged where the pointer
last was) or in `about_to_wait` — the browser's one-`pointermove`-per-frame
model. `on_move`, `data-ondragmove`/`data-ondragover`, `onmousemove` and hover
all see the latest position once per batch, not every raw report. The drag arm
of `MouseMove` no longer calls `resolve_and_repaint`: `on_move`'s signal writes
patch the DOM, and the layout runs once at `AboutToWait` or in the paint
preamble. `perf_stats_tests::pointer_moves::queued_drag_moves_lay_out_once` pins it (5 moves,
1 layout; it was 5). The layout is **owed**, not skipped
(`RinchApp::drag_layout_owed`): `handle_event` settles it before any event
other than a move, so a release, press or wheel delivered in the same batch as
the last move — the coalescer flushes the move right before it, and so do an
MCP `mouse_move` + `mouse_up` in one wake and an embed `update(&[move, up])` —
is hit-tested against the box where that move put the dragged element.
`a_release_right_after_a_drag_move_sees_the_moved_box` and
`tests/main_thread/embed_drag_release.rs` pin it. A fast sweep also skips the drop targets
it crossed between two batches, so an intermediate `data-ondragenter` /
`data-ondragleave` pair never fires, as in a browser. Embed and Android feed moves themselves and are not
coalesced, but get the once-per-frame drag layout.

**A drag belongs to the document that armed it (issue #139).** `Drag` state is a
single thread-local, but a thread can pump several documents' pointer streams
through it — a desktop window and its DevTools panel are two `RinchApp`s on one
thread, and so are two embedded `RinchContext`s. Only the document whose events
armed the drag drives it: another document's `MouseMove` does not reach
`on_move`, its `MouseUp` does not fire `on_end`, and `Drag::is_active()` answers
`false` there (so a drag in one window never freezes hover in the other). A drag
armed **outside** any document — from a timer armed in `main`, a menu
callback — belongs to no document in particular and stays drivable by anybody.
On rinch-web a drag armed in a press's handler is its root's (#2811), but the
pointer stream after the press is dispatched as no root's (a gesture may cross
into another root), so it drives the drag wherever the pointer goes. Nothing changes for a single-window
app. **An effect counts as its document's code** (issue #295): the effect queue
is thread-global, so a write in document A's handler flushes document B's
effects inside A's `handle_event` — but every `Effect` and `Memo` records the
document current at its creation (`RinchApp::mount_component` marks the mount,
`handle_event` the dispatch) and re-enters it around every run, so a drag armed,
or an interceptor registered, from B's effect belongs to B. **So does a timer,
a parked continuation (an `rinch-http` completion), a `run_on_main_thread`
closure and a `rinch-ws` callback** (issue #963), **and a menu, tray,
hotkey, notification, focus-target or `rinch-android` callback** (issue
#1032): each records a `rinch_core::CallbackFrame` — the document *and the
context root* current where it was armed, queued or registered (beside its
owner, where it has one; a focus target takes its node's document) — and runs
inside `CallbackFrame::enter`, as an effect re-enters both (#136), so its
interceptor install or clear is that document's rather than reaching every
document on the thread, and a `use_store` in a timer armed in an embedded
`RinchContext` resolves that context's store; one armed from `main` or queued
from a worker thread runs under no document at the thread-global root,
wherever it is fired — a menu item made in `main` included, even when the DOM
menu bar fires it inside a document's click; in an embedded `RinchContext`
such an item resolves the thread-global store namespace, not the hosting
context's, so `use_store` there panics for a store only that context created
(build the item inside the context's component instead). One that outlives
its context — an `unowned` timer of a dropped `RinchContext` — runs in that
dead root: it reads none of the context's stores (they were cleared with it),
and a `create_store` there leaves an entry nothing clears. The dismiss stack
and the interceptors are not re-entered this way: they run at the dispatch's
root, which in embed is the thread-global one (#1665). (Two desktop *windows* do not cross-feed a plain mouse drag on their own —
the pointer is grabbed to the pressing window while a button is held — so this
matters for an embed host pumping several contexts from one event stream, and
for a drag left live past a missed `MouseUp`.)

**Arming a drag ends the live one through its `on_cancel` (issue #293)** —
whichever document armed it, the same one or another. There is one slot, and a
press that arms a drag while another is live usually means the old drag's
release was never delivered: swallowed in its own document (#189), or in
another document on the thread, since the pointer is grabbed to the pressing
window while a button is held. So `Drag::start()` ends it the #189 way —
`on_cancel` with the last coordinates it delivered, never `on_end` — before
arming the new one. It used to drop the old drag with neither callback run,
which #139 made reachable: a second document's `is_active()` answers `false`,
so it no longer held off arming. A superseded drag whose arming scope was
disposed is dropped silently (#141), and a drag armed from inside the
superseded one's `on_cancel` is superseded in turn (at most 8 cancels per
`start()`, then the leftover is dropped with a warning). Every `on_cancel` —
this one, a heal, a pointer-cancel — runs under its own drag's owner and
arming document, not the caller's. A second finger's press on rinch-web is a
press like any other, so its drag cancels the first finger's. Two *simultaneous*
pointer-capture drags — one per finger, or one per context — are not possible:
the slot holds one.

**A drag whose release was swallowed heals itself (issue #189).** A native
context menu, a modal dialog, a window-manager grab, or the pointer leaving a
non-capturing surface can eat the `pointerup` that should have ended a drag,
leaving it armed for the rest of the session and following the cursor with no
button held. On a move that reports the primary button/contact released, the
drag ends through **`on_cancel`** — not `on_end`: a release nobody saw has no
trustworthy commit position, so the honest ending is the teardown one, with the
last coordinates actually delivered to `on_move`.

The backend says which by calling `update_drag_with_button(x, y,
PrimaryButton::{Down,Up,Unknown})`; `update_drag(x, y)` is exactly the `Unknown`
form. Three states rather than a bool because a backend that cannot see the
button state is a real case: **rinch-web reports `Down`/`Up` from `buttons & 1`
and heals on the move; desktop reports `Unknown`** and heals by asking the OS
(below). `PlatformEvent::MouseMove` carries no button mask, and neither does
winit's `PointerMoved` behind it, so the move itself says nothing — and a flag
the runtime kept itself would be no help, since the missed `MouseUp` that
strands the drag is the same event that would have cleared the flag. Nothing is
ever ended on a guess: `Unknown` behaves exactly like `Down`.

**Desktop asks the OS whether a mouse button is held** (#381,
`shell/held_buttons.rs`): X11 (Linux and the BSDs, `held_buttons/x11.rs`)
XInput 2 `XIQueryPointer` on each master
pointer over rinch's own connection (buttons 1–3 and 8 up — back and forward
count; 4–7 are the wheels; a master made later, `xinput create-master`, is
followed through the `XIHierarchyChanged` events the probe selects on the
root, read without a round trip before each question; a connect that fails is
tried again only after `RECONNECT_AFTER`, 1 s), falling back to core `QueryPointer` (buttons 1–3
only; the core mask has no bit past 5) without XInput 2, Windows `GetAsyncKeyState`
on every mouse button (physical, so a swapped mouse needs no mapping), macOS
`+[NSEvent pressedMouseButtons]`; Wayland has no such query and answers `None`,
which heals nothing. Any button held counts as held. The answer is the state
*now*, which can be ahead of the event stream — a release the OS has processed
may not have reached winit yet — so `shell/rinch_runtime/release_watch.rs`
judges it in two steps. At the end of each turn (`about_to_wait`, before the
turn's last move is handed over), while the shell believes the mouse is pressed
(`pressed_pointers`) and the app says a press holds the pointer
(`RinchApp::press_holds_pointer`, scoped to its document), it asks — but only
on a turn with a mouse move, and no sooner than `ASK_INTERVAL` (50 ms) after
the last question about that press (#3661). On X11 a question is a synchronous
round trip to the server, about 4–5 µs locally (measured on Xvfb and
Xwayland) and one network round trip on a remote display, on the event loop's
thread; asked at every turn's end, a drag paid it on every pointer move (250
questions in a second of a drag at 250 turns a second, now 20) and on every
frame with no move (an auto-scroll under a resting pointer; now none). An
answer within the interval adds nothing: the confirming question has to come
from a turn begun `SETTLE` after the suspecting one anyway. A "held" answer
is trusted for the interval, so a release missed just after it is suspected
up to 50 ms later. A press or release resets the interval. The first
"nothing held" only *suspects*. A later "nothing held" confirms only at the end
of a turn that **began** (`new_events`) at least `SETTLE` (50 ms) after the
suspicion. The bet is that by then every event the OS generated before its
answer has reached the window and been dispatched, so a release that was
merely in flight has ended the gesture the ordinary way; 50 ms is a judgement,
not a bound any of the three platforms promises (a stalled compositor or window
server could exceed it, and that release then commits nothing). Any press or release resets the watch, and so does a "held"
or `None`. The judgement is made only at the end of a turn, never at a mid-turn
flush: the move queued before an in-flight release is flushed when the next
event arrives, and it must not be the one that cancels. A confirmed verdict
rides on the turn's last **mouse** move (a turn with none keeps it for the next
that has one; a stranded gesture only shows when the pointer moves): the shell
lifts the mouse from `pressed_pointers` and hands the move over under
`app::released_buttons::report()`, and `handle_event_inner` takes that proof
before the preamble and calls `heal_missed_release` with the mouse's pointer id
— the same ending as a press or a blur, for every gesture below — then treats
the move as an ordinary hover move. Nothing is judged while no winit mouse
press is held in that window, so a gesture armed otherwise (an injected debug
press, a timer, a touch or pen) is left alone unless the real mouse is also
pressed there; nor while a file dialog the window parented holds its input
(the dialog would drop the proof's move). The tests run the watch on a frozen
clock (`release_watch::clock`), so "within the settle" never depends on how
fast CI is. So a stranded gesture follows the pointer for at most about
`ASK_INTERVAL + SETTLE` (100 ms) after the missed release, ending on the first
move after that. Pins: `shell/rinch_runtime/release_watch_381_tests.rs`
(the card-move and card-resize shapes, the in-flight release committing, the
settle, `None`/held ending nothing, the question count per interval and per
moveless turn, a press that holds no pointer never asking),
`release_watch.rs`'s unit tests, `app/tests/missed_release_os_381_tests.rs`,
and `shell/held_buttons/x11_tests.rs`: the XInput 2 mask, the connect
back-off, and three live tests that each start a private `Xvfb -displayfd`
and press buttons through XTEST (buttons 1–3, 8 and 9 and the wheels; a master
pointer made after the probe opened; a broken connection replaced). Without
Xvfb they say so and pass, unless `RINCH_REQUIRE_XVFB` is set, as CI's `unit`
shards set it (and install `xvfb`). A rootless Xwayland will not do: its XTEST
does not move its button state.

**Desktop heals on the next event that proves the release was missed** (issue
#381), through `rinch_core::heal_missed_release` — the same `on_cancel` ending,
at the last move. Two events count: a **left `MouseDown`** while the drag is
live (a button cannot be pressed twice without a release in between), handled
*before* the press is dispatched so its handlers never see the stranded drag
and a drag the press arms is not the one ended — and before the built-in text
context menu can swallow it, so the press that closes that menu heals too (its
release used to commit the drag through `on_end`); and **`WindowFocus(false)`**.
The blur rule is a trade-off, not a proof: on Windows deactivation takes the
pointer capture and the release does go to another window, but on X11/Wayland
the press's implicit pointer grab still delivers it, and a blur mid-drag can
come from a transient keyboard grab (a global hotkey, a WM holding Alt+Tab) —
that healthy drag is cancelled too, and its release then commits nothing.
Accepted because it fails safe: a cancel, never a wrong commit. Before #381 the next unrelated
click's `MouseUp` ran `finish_drag` and **committed** the stranded drag's
`on_end` at that click's position. A right or middle press proves nothing (a
chord can be real) and ends nothing. The left-press proof does not ask which
button armed the drag, so a middle- or right-button drag is ended by a left
chord press (it used to be committed by that press's release), and a "grab mode" drag armed with no
button held (a shortcut, a timer) and placed with a click is cancelled by that
click, as rinch-web cancels it on its first move: arm a `Drag` from a press. Both events also release the editor's
drag-select (`registry::DRAG`, the same shape — #294). Between the
swallowed release and that next press or blur, the OS query above ends it on
X11, Windows and macOS; on Wayland the drag still follows a pointer with no
button held until one of them (a native context menu that takes a grab without
blurring the window leaves exactly that). Because the shell folds a desktop
touch contact into a left press, a second finger's press ends a drag the first
finger is making, as a second finger's drag already does on rinch-web. Its
moves, its lift and its cancel do not (see "A gesture follows the pointer that
pressed" below). Every
heal is document-scoped like the rest of the drag — another document's idle
pointer, press or blur
cannot tear down this one's live drag. Pins: `app/tests/missed_release_381_tests.rs`.

**The same two events, and the OS query, end every other press-armed desktop gesture** (#1028),
through one `RinchApp::heal_missed_release`: an element drag of the DOM DnD
suite (below) is **cancelled** — `data-ondragleave` on the target and
`data-ondragend` on the source, **no** `data-ondrop`, which is HTML's cancelled
drag and exactly what Escape and `PointerCancel` do (`cancel_active_dnd`); a
press on a `draggable` whose release went missing before the threshold is
**discarded**, not clicked; and a scrollbar-thumb drag and a read-only
text-selection drag are released, the selection kept. Before #1028 the next
unrelated click's release **dropped** a stranded element drag on whatever
target it was last over, and a stranded thumb or selection went on scrolling or
extending until some release arrived. The press heal and a `PointerCancel` share
`release_press_gestures`; they differ in the pointer-capture drag (the heal is
document-scoped, a `PointerCancel` that names no pointer calls the unscoped
`Drag::cancel`) and in `:active` (the heal does not clear it: after a press the
new press sets its own, but after a blur nothing does, so `:active` stays on the
element the stranded press was on until the next left release — pre-existing, as
before #1028). A `PointerCancel` that **names** its pointer (desktop: winit's
`PointerLeft` for a touch with no release before it, a rejected palm or a
compositor gesture; `RinchApp::cancel_named_pointer`) is between the two:
document-scoped like the heal, clears `:active` like a cancel, and ends only
what that pointer holds. winit sends the same `PointerLeft` after an ordinary
lift; the shell drops that one, since the finger is up already.
The blur trade-off above applies to
all of them. Pins: `app/tests/missed_release_1028_tests.rs`,
`shell/rinch_runtime/touch_cancel_tests.rs`.

**A gesture follows the pointer that pressed** (`app/press_pointer.rs`). There is
one set of document gestures, not one per finger, and the desktop shell names the
pointer of every event (`render_surface::set_current_pointer`: the mouse, a pen,
each finger). The last left press's pointer owns the press gestures (element drag,
scrollbar, range, the text, field and editor drag-selects, a click waiting for its
release, `:active`), and a `Drag` belongs to the pointer whose press armed it, of
any button (`rinch_core::note_press_pointer`, `drag_follows_pointer`). Another
pointer's move, release or cancel leaves them alone; it reaches the render surface
that pointer holds, and `data-onmousemove` / `data-onmouseup`, and nothing else:
no hover while the gesture lasts. The OS's "no mouse button held" (#381) ends only
the mouse's. Another pointer's left **press** still ends them and takes over. So
with a finger resting on the page, a second finger's drag is its own. Before, the
resting finger's travel drove that drag and its lift committed it there. A field
drag-select autoscrolls to its own pointer (`press_pointer_pos`), as `cursor_pos` is
any pointer's last. A press or release is judged where its own pointer is: a
finger's and a pen's carry their position, and the shell keeps the mouse's
(`ShellWindow::mouse_pos`) and hands it over as a move first if another pointer moved
since (#3951). The owner is forgotten when it comes up, so a `Drag` started
later with nothing held is anyone's. An event that names no pointer (Android, whose
recognizer reports one touch; embed; the debug server) may be anyone's too, and so
may a gesture whose press named none. Pins: `app/tests/second_finger_tests.rs`,
`shell/rinch_runtime/touch_cancel_tests.rs`.

**A gesture ends on the release of the button that started it** (#1087). The
`MouseUp` arm ends the left-armed gestures — an element drag (dropped, or
clicked while still pending), a scrollbar-thumb drag, the read-only text and
editor drag-selects, `:active` — on a **left** release only; a right or middle
release while the left button is held is a chord, and it used to drop a live
element drag wherever the pointer was. `data-onmouseup` and a focused render
surface still get every release with its button. A pointer-capture `Drag` ends
through `rinch_core::finish_drag_for_button`, on the release of the button it
belongs to: the button of the last press when `Drag::start` ran, which desktop
reports for **every** press, handler or not, through
`rinch_core::note_pointer_press` before dispatching it. So a drag armed by a
right press ends on the right release, and one armed outside any press (a
timer) belongs to the most recently pressed button. rinch-web keeps `finish_drag`: a browser's `pointerup` fires only
once every button is up. A right or middle press also no longer starts,
restarts or clears a read-only text selection. Pins:
`app/tests/mouse_up_button_1087_tests.rs`.

**A right or middle press does not click** (#1093, a behaviour change on
**both** backends). A `data-rid` (`onclick`) runs for a **left** press only, as
a browser's `click` does: a right press is a `contextmenu` (a live
`data-oncontextmenu`, else the #813 text menu on a text target, else nothing —
except on a `data-drag-window` region, which a right press still drags, since
the window drag is not a click and was left out of scope) and a middle press an
`auxclick`, which rinch has no attribute for. Desktop used to click the
`data-rid` under either — a right-click on a `Button` ran its `onclick`, and so
did an Android long press, which the touch translation delivers as a right
press — and so did rinch-web whenever no `data-oncontextmenu` was in the
ancestry (measured in Chrome 153). The press still does everything a browser's
`mousedown` does: `data-onmousedown` / `data-onmouseup` fire for every button
with it in `get_click_context().button`, focus moves as before, and the
`data-rid` still stops `handle_click_with_button`'s claim walk, so a right press
on a titlebar button does not drag the window. **An app that handled a
right-click in `onclick` must move it to `oncontextmenu`, or to `onmousedown`
reading `get_click_context().button`.**

**The one exception is a backdrop.** Dismissing an overlay on a press outside
it is a `mousedown` of any button (native menus; Mantine's `useClickOutside`),
and every dismiss backdrop is a `data-rid`, so a `data-rid` element that also
carries `rinch_core::events::BACKDROP_ATTRIBUTE` (`data-backdrop`: on unless
`"false"`, like `data-nofocus`, and removed by a falsey reactive `bool`)
runs for every button on both backends. `ContextMenu`, `DropdownMenu`,
`Select`, `Popover`, `ColorInput`, `Modal`, `Drawer` and the DOM menu bar's
overlay carry it; **a custom overlay's backdrop needs it too**, or a right
press outside it is swallowed by the backdrop and does nothing. Pins:
`app/tests/right_press_click_1093_tests.rs`, `app/tests/backdrop_any_button_1093_tests.rs`
(an Android long press outside a `ContextMenu` included),
`rinch-components/tests/it/backdrop_any_button_1093.rs`,
`rinch-web/tests/it/focus/right_press_click_1093.rs`.

**A press on a `<label>` activates its control** (#866; guide: `rsx-syntax.md#labels`).
Desktop's half of HTML's label activation, which rinch-web gets from the
browser. In `handle_click_with_button`'s phase 3, a **left** press resolves
`pressed_label` (the nearest `<label>` up the box tree from the hit, `None` if
interactive content — `button`, `a[href]`, non-hidden `input`, `select`,
`textarea`, `details`, `embed`, `iframe`, `audio`/`video[controls]`,
`img[usemap]` — comes first; a `tabindex` is not interactive content, as in
Chrome 156) and its `labeled_control` (`for`: first element in tree order with
that `id` in the label's tree, kept only if labelable — no fallback; else the
first labelable descendant). After the press's own `data-rid` (if any) runs,
`activate_label_control` re-resolves the control on the tree as it is now
(Chrome resolves `label.control` after the label's listeners; a handler that
removed it forwards nothing), returns for a disabled control
(`node_is_disabled_in_tree`, fieldset included), calls `try_focus_input` (the
`focus()` path: kept selection, a `<select>` closed) and then dispatches the
nearest live `data-rid` above the control through `dispatch_rid_click` —
unless it is the node the press already dispatched. Chrome 156's sequence for
a press on a label is `click@label | focus@control | click@control`; a browser
would run a handler above both twice (the second click bubbles back), and
rinch runs it once, as rinch-web's #272 duplicate rule does. A press that
claims `data-drag-window` activates no label. rinch-web applies the same rule
(#2033): a gesture records the `data-rid`s its press ran (`GESTURE_RAN`, in
`dispatch_click_at`) and, when it suppresses the trailing click on or inside a
`<label>`, that label's `control` (`GESTURE_LABEL_CONTROL`; not when that
click was `preventDefault`ed, since the label then forwards nothing). The record
is consumed by the forward, which the browser dispatches synchronously in the
same task; an unconsumed one is cleared by a `setTimeout(0)`, one task later
(on a real click a microtask checkpoint runs after each listener, before the
forward, so a microtask clear would be too early). The forwarded click at that control dispatches its nearest live
`data-rid` if the press did not run it, and is suppressed if it did or if the
press ran nothing (an activated drag); a trailing click outside any label stays
suppressed. Web pins: `crates/rinch-web/tests/it/focus/label_onclick_2033.rs`. Desktop
pins:
`app/tests/label_activation_866_tests.rs`.

**A checkable input rinch writes keeps its state through a click (#3169).** A
click toggles a checkbox (or checks a radio, unchecking its group) *before* any
listener runs. For `Checkbox`/`Switch`/`Radio` the `onchange` sits on the
wrapping label and runs on `pointerdown`; its effect wrote the new state onto
`.checked`, and the trailing click — on the input, or the label's forward to
it — flipped it back, so the native state was always one toggle behind. The
document click listener now starts with
`event_delegation/checkable.rs::undo_native_toggle`: for a checkbox or radio
that rinch has written `checked` on (`mark_checked_owned`, called by
`sync_presence_property`), when the click resolves to a live `data-rid` outside
a render surface and the editor, `.checked` is set back to the attribute's
presence, and an owned radio's whole group with it. That runs before the
click is dispatched or suppressed, so the handler's effect is the only change.
Not `preventDefault`: the cancelled-activation step restores the pre-click
value *after* every listener, overwriting what a keyboard activation's handler
just wrote. Any write counts, a static `checked: true`/`false` included (rsx
sends both to the backend), as on desktop where a static `checked` never moves.
A checkbox with no `checked:` (never written) keeps the native toggle, and so
does one with a `data-oninput`/`data-onchange` at or below the `data-rid`
element (a self-reporting checkbox in a clickable row: its `change` reads
`.checked` after the toggle). The `change` listener's committed-value skip
(#226's Enter duplicate) no longer applies to a checkbox or radio: Enter never
toggles one, and its `"true"`/`"false"` repeats whenever the app moved it. Pins:
`crates/rinch-web/tests/it/components/checkable_sync_3169.rs`.

### Native range inputs (#3730)

A press on an `<input type=range>` is the runtime's own capture, like a
scrollbar drag, not the app's `Drag` builder (`app/range_drag.rs`, the
geometry in `rinch_dom::form_control::range_track`). Measured in Chrome 159
(Playwright driving real Chrome; the Playwright MCP's browser does not drag a
slider at all, so check with a script):

- `on_primary_press` asks `press_range_input` after the editor and scrollbar
  checks and **before** `claim_press_focus`: Chrome fires the press's `input`
  ahead of its `focus`. Off the thumb the press sets the value under the
  pointer (`oninput` only); on the thumb it moves nothing. Either way it
  stores `RinchApp::range_drag` (the input and its value before the press),
  which `pointer_captured` counts, so hover and `mouseleave` wait, and which
  keeps a `draggable` ancestor's pending drag from arming (Chrome starts that
  drag too once the pointer moves; rinch gives the press to the slider).
- Each move (`drag_range_to`, after the scrollbar drag in `on_mouse_move`)
  sets the value under the pointer, wherever it is: the thumb's centre follows
  it and a grab's offset is not kept, as Blink's `SetPositionFromPoint`. An
  input gone, disabled or no longer a range ends the drag silently.
- The primary release, and `release_press_gestures` (a cancel, a healed
  missed release), call `release_range_drag`: `onchange` when the value
  differs from the press's start, so a drag back to the start fires none. A
  key that steps the range mid-drag fires its own `onchange` and moves the
  start to its value (`write_range_value`), so Chrome's one `change` stays one.
- The track is the content box (129x16 when unsized, #3738); the thumb is a 16px square
  (`RANGE_THUMB_SIZE`) on its middle line, its left edge at
  `fraction × (width − 16)` (mirrored for `dir=rtl`). The value is
  `(x − 8) / (width − 16)` of the range, clamped onto the step; an input no
  wider than its thumb reads its minimum's end. rinch paints no native thumb,
  so this is the geometry a press is measured against, not a drawn one.
- Focus is `resolve_click_focus`'s: a non-text `<input>` is a generic
  focusable, so every button's press focuses it, as Chrome's mousedown does.
  Only the primary button moves it. A disabled range takes neither.

Pins: `rinch/src/app/tests/range_pointer_3730_tests.rs` (the pointer path)
and `rinch-dom/src/form_control/range_track_tests.rs` (the geometry), each
value Chrome's for the same box.

### File Drop (OS → App)

File drops from the OS use `data-onfiledragenter`, `data-onfiledragleave` attributes, and `register_file_drop_handler` for the actual drop. See the File Drop section of UI Zoo for an example. The drop handler reads the drop point and its element's painted box through `get_click_context()` (`dispatch_file_drop` sets it, #1650; logical window px, as a click's), and so do the files an editor hands back from a mixed drop. rinch-web dispatches no `data-onfiledrop` (a browser drop has no paths); its `ondropfiles` handler reads the same context (below).

**From winit to the `File*` events (#1962, `shell/os_file_drag.rs`).** Since
winit 0.31.0-beta.3/4 an OS drag is a data transfer on every platform:
`DragEntered { id, position }` (X11 gives no position until the first
`XdndPosition`), `DragPosition`, `DragDropped { id, .. }` (no position, no
paths), `DragLeft`, and the data fetched asynchronously
(`fetch_data_transfer` → `DataTransferReceived`). A drag is rejected unless
the app accepts an action. `OsFileDrag` is the state machine, with no event
loop in it: a drag counts only if it offers a URI list (`TypeHint::UriList`);
it is accepted as a copy, or a move for a source offering only that
(`set_valid_dnd_actions(id, [Copy, Move])`, the pair the beta.2 fork's Wayland
DnD accepted), its URI list is fetched once a position is known, every position
is a `FileDragMoved`, the paths arrive as one `FileHoverEnter` each at the last
position, a drop is one `FileDropped` at the last position, and a leave naming
the hovering transfer is `FileHoverCancelled`. A drop whose paths have not
arrived waits for them (fetched then if the hover's fetch failed; a fetch that
fails at the drop drops no paths); one whose paths do not come within
`DROP_TIMEOUT` (3 s: X11 logs a failed selection read and answers nothing)
ends as `FileHoverCancelled`, which takes the drop caret and the hover target
away. A new drag entering (a second seat, a quick second drag) first ends,
with one `FileHoverCancelled`, both a drag still hovering (whose end never
came) and any drop still waiting (discarded, with a warning): the app holds
one drag's state (`RinchApp::file_drag`, its caret, `file_hover_target`), so a
late drop handed over while a new drag hovered would land at the new drag's
caret and end it, and the new drag would start with the old one's state. A read that
would block or deadlock (`WouldBlock`, `Deadlock`) waits for the next
`DataTransferReceived`; any other error reads as no paths. A failure is logged
once per drag (`DragStep::Warn`); a failed hover fetch is not retried per move.
The runtime's wake (`tick_caret_blink`) includes the next drop deadline. `file:` URIs become paths with `url::Url::to_file_path`;
other URIs are left out. Positions are winit's physical px, made logical
before `OsFileDrag` sees them. So the app sees the beta.2 shape, except that
the paths now follow the entry by a moment on every platform (on Wayland they
used to come only with the drop), and a drag that hovers before they arrive
is path-less, as Wayland's whole hover used to be (`FileDrag::paths_known`).
Pins: `shell::os_file_drag::tests`, which drive `run_steps` through a fake `DragHost` as well.

**`ondropfiles` (`data-ondropfiles`, #1771)** is the cross-platform form: the
files as `rinch_core::file::LocalFile`s (`file.rs`: a name, a size, an optional
path and an `Rc<dyn FileSource>` read on demand — a path on a spawned thread
woken through its `Send` waker, a browser `File` with a `FileReader`'s single
`loadend`, bytes in memory). Registry `FILES_DROP_REGISTRY` in
`events/handlers.rs` (owner and context root re-entered, untracked, one batch).
Desktop: `dispatch_file_drop` walks to the first node carrying a **live**
`data-onfiledrop` or `data-ondropfiles` and fires each it carries, paths
first; the files are `LocalFile::from_path` (one `stat` each; a path that
fails it is left out of the files, not the paths), and the hover walk
(`find_file_drop_target`) counts either attribute. The editor's leftovers
(`editor_file_drop`'s `rest`) reach both kinds. Web
(`event_delegation::install_file_drop`): document **bubble** `dragover`/`drop`
listeners that prevent the default over the nearest element with a live
handler of **either** kind (`nearest_drop_zone`, the desktop walk's rule, so
nested zones agree) when the drag carries `Files`, dispatch when that element
has `ondropfiles`, and skip an event already prevented (so a host page's own
earlier document listener that prevents the drop silences them) — the editor's capture `on_drop` prevents every drop it
is involved in and hands the files it did not take (non-images, everything on a
read-only editor or a drop with no picture) to `dispatch_dropped_files` itself.
**The drop point** (#1822): both backends set the `ClickContext` before an
`ondropfiles` handler runs — the drop point (desktop logical window px, web
the `drop` event's client px, each the frame its clicks use), the box of the
element carrying the handler (not the child the drop landed on), the viewport,
the modifiers held and `MouseButton::Left` — on the editor-leftover path too
(web `dispatch_dropped_files` calls `set_click_context_for` with the zone).
Pins: `rinch/src/app/tests/files_drop_1771_tests.rs`, `rinch-web/tests/it/pointer/files_1771.rs`;
the context: `rinch/src/app/tests/file_drop_click_context_1650_tests.rs`,
`rinch-web/tests/it/pointer/drop_point_1822.rs`.

**The picker** (`rinch::file::FilePicker`, web always, native with
`file-dialogs`): `pick()` starts the picker when called (a browser needs the
user gesture) and returns a future; `open(cb)` is `pick()` in `spawn_local`.
`try_pick()` / `try_open(cb)` are the same with a `FileAnswer`. iOS: "iOS's file
dialogs" in `platform.md`.
Native: rfd's asynchronous dialog, shown beside the event loop and parented
to the asking window (#3146; "Dialogs that leave the loop running" in
`platform.md`). Web: a hidden
but rendered `<input type=file data-rinch-file-picker>` in `<body>` (an input
that is not rendered makes `showPicker()` throw `NotSupportedError`), one
closure on `change` and `cancel` that removes the input, takes itself off
it and drops itself (#1855: the input outlives the answer, and a later
`change`/`cancel` at a listener whose closure was freed threw "closure invoked
recursively or after being dropped"; pinned by `files_1771.rs`
`an_answered_picker_input_takes_later_events_without_throwing`), and
`showPicker()` — which throws `NotAllowedError` without user activation where
`click()` is ignored silently and no event would ever come; then the future
resolves empty and a warning is logged once — **unless** the click is being
dispatched from a touch/pen `pointerdown` (which grants no activation; #1582
runs such a click on contact when nothing can scroll): rinch-web marks that
dispatch with `rinch_core::events::set_press_without_activation(Some(pointer
id))`, and the picker (`Session::show_on_release`) opens on that pointer's
`pointerup` (activation-triggering for touch and pen), resolving empty on its
`pointercancel`. `click()` where `showPicker` is missing or refuses for another
reason, refused when `navigator.userActivation.isActive` says no. Where the
input has no `oncancel`, a `focus` listener on the window resolves empty
`FOCUS_RETURN_MS` (1 s) after the focus returns with no `change`. The future
holds the `Session` (listeners hold it weakly; its `Drop` takes the input away and every
listener off its target before freeing it). A desktop read is `std::fs::read` of a regular file only (a
FIFO or device is refused, `metadata().is_file()`), whole. Pins add
`rinch-web/tests/real_touch_picker_1771.rs` (trusted CDP touch, run by
`tests/support/run_real_keys.sh`). Playwright's Firefox grants every page
activation, so the test's no-gesture phase runs only when
`navigator.userActivation.isActive` is false.

## A raw surface's pointer (#3893)

A `RenderSurface` with a raw input handler hears the pointer from the router, ahead
of everything on this page; the document still gets the same events for hover, focus
and drags. The mechanism is in `game-engine.md` "Raw input"; the pointer's rules:

- **Every move**, not one a frame: the shell routes each `PointerMoved` before it is
  queued, the web each of `getCoalescedEvents()`.
- **A press owns its pointer** until its last button is up, over a hole or out of
  the window. A chord's buttons go to the first button's owner. A press that began
  elsewhere sends the surface nothing, not even its release over it.
- **Missed releases** are made up: a press of a button already down, winit's proof of
  a missed release (#381), a web move with `buttons` 0.
- **A press that goes on past an overlay it closed** (`events::repeat_press`, #2170;
  an open `<select>` list, #3457) is routed again too, so a surface under the
  overlay hears it once.
- **Touch** is only `RawInput::Touch`, each finger its first surface's, never a
  button or a move. A platform cancel, a blur and an unmount send `Cancelled`.
- **Under a lock** there is motion and no positions. Buttons and the wheel go to the
  lock's surface, at the place the lock found the pointer.
- **A blur** releases every button and cancels every finger. The real releases,
  later, are nobody's.
- **An unmount** with a press or the lock sends the releases at the last place in the
  surface's own space, as it has no box any more.

## The element wheel event (`onwheel`)

`onwheel` is written to `data-onwheel` and registered with
`register_wheel_handler` (`Fn(&WheelEvent) -> bool`, its own `WHEEL_REGISTRY`
in `rinch-core/src/events/handlers.rs`, freed with its scope like every
handler). Both backends collect the `data-onwheel` ids from the element under
the pointer up to the root **before** calling any (a handler may change the
tree), then `dispatch_wheel_handler_chain` offers them nearest first and stops
at the first `true`, each call in its own `batch`.

- **Desktop** (`app/wheel_dispatch.rs`, `on_mouse_wheel`, the handler of `PlatformEvent::MouseWheel`):
  one shared hit test; a render surface under the pointer takes the wheel
  first, unchanged; otherwise `offer_element_wheel` runs the chain, and a
  consumed wheel skips both scroll-container halves (vertical and horizontal)
  and requests a redraw. `PlatformEvent::MouseWheel` has winit's sign (positive
  `delta_y` = wheel away from the user), so the `WheelEvent` is built with
  both deltas negated into the DOM's sign. A line wheel arrives as
  `PlatformEvent::MouseWheelLines` (#2287) and is handled as the
  `MouseWheel` of 40 px a line (`WHEEL_LINE_PX`) — `handle_event` re-enters
  itself with that event and `SmoothWheelState::line_wheel` set — so every
  site that matches `MouseWheel` sees it; pixel deltas are already logical
  (#299). A `WindowEvent::PinchGesture`
  no surface takes goes to `RinchApp::pinch_as_wheel`: a Ctrl wheel with
  `delta_y = -100 ln(1 + delta)`, so `WheelEvent::zoom_factor()` gives back
  winit's `1 + delta` — the same e-per-100-px curve as
  `render_surface::wheel_zoom_scale`. Touch pans from `shell/touch_gesture/`
  are `MouseWheel`s too and reach `onwheel` (a browser sends no wheel for a
  touch pan); `PlatformEvent::MouseWheel` carries no source to tell them apart.
- **Web** (`rinch-web/src/event_delegation/wheel.rs`, `install_wheel`): one
  document-level `wheel` listener, bubble phase, **`passive: false`** — Chrome
  treats a document-level wheel listener as passive by default, and a passive
  one cannot `preventDefault()`. A consumed wheel is `preventDefault()`ed (no
  scroll, no page zoom for a pinch, which browsers send as `ctrlKey` wheel).
  `deltaMode` lines are ×40, pages × the viewport height; `x`/`y` are client
  px. A render surface's canvas listener `stopPropagation()`s, so a surface
  still takes the wheel first, as on desktop. Not passed through
  `add_capture`: that helper registers with a `bool` and cannot ask for a
  non-passive listener.

**`WheelEvent::target`** is the element under the pointer, the DOM's
`event.target`: desktop takes the nearest element at or above the hit (a text
node's parent) in `offer_element_wheel`'s walk, the web the nearest element
with a `__nid` at or above `event.target` (raw HTML an app injected has none).
A pinch carries it too. With **`NodeHandle::handle_for(id)`** a handler turns
it into a handle on its own element's document and walks up, and
**`NodeHandle::can_scroll_toward(dx, dy)`** (`DomScroll::can_scroll_toward`)
answers whether the default scroll would move that element by a wheel of
those signs. Desktop answers with `rinch_dom::paint::scrollbar::
can_scroll_toward` — the very rule the wheel picks its container by (below):
`overflows` on an axis with a non-zero delta, not `scroll_locked_out`, room up
to the range's end on the device grid (#1543, drag auto-scroll's test). The
web answers by computed `overflow-x/y` `auto`/`scroll`, `scroll_locked_out`,
and the unrounded `scrollTop`/`scrollLeft` against the browser's own end:
Firefox's `scrollTopMax`/`scrollLeftMax` (fractional, to 0.05px), else
`scrollHeight - clientHeight` with a slack of one device pixel (+0.01) above a
device scale of 1 and half a pixel at 1 — at 1.5 Chrome and Firefox stop a
200.4px list of 800px at 599.33 where the sizes say 600 (measured, Chrome 153
`--force-device-scale-factor=1.5` and Firefox 155 `layout.css.devPixelsPerPx
1.5`), and at 1 the end is whole, so a list a pixel short of it still has
room. RTL's `scrollLeft` runs `-span..0`. A handler that holds scrollable
content uses the pair to decline the wheels that content can take — the
node-graph canvas does (`docs/design/node-graph.md`).

**Which container the desktop wheel scrolls** (review of #2084,
`hit_testing::wheel_scroll_target`): the nearest of the hit and its
ancestors, then the body, that `can_scroll_toward` the wheel — **one**
container for the whole wheel. So a list at its end chains to the scroller
around it, as a browser does for a new gesture, and a diagonal wheel over a
strip that scrolls only sideways moves the strip and drops the vertical part
rather than scrolling the page with it (measured with trusted wheels in
Chrome 153 and Firefox 155 via Playwright: a `(40, 6)` and a `(30, 40)` wheel
over such a strip move it `(40, 0)` / `(30, 0)` and the page not at all;
until this change the two axes went to two containers). Only the axes the
container overflows on move. A walk that met no container overflowing on a
wheel axis falls back to the container under the point
(`find_scroll_container_at_point` and its horizontal twin, the fixed-overlay
case); one that met containers which could not move (at their end, or locked
out) does not, so a locked page is not reached around the lock. Not
modelled: a browser **latches** a gesture to its scroller, so the rest of a
flick that brings a list to its end does not scroll the page; desktop chains
per wheel (the node-graph canvas latches its own gestures).

**Shift turns the default scroll sideways** where the platform does
(`events::shift_wheel_turns_sideways`, `WheelEvent::scroll_deltas`): a wheel
with Shift held and `delta_x == 0` scrolls horizontally by its `delta_y` on
Linux and Windows, as Chrome and Firefox do there, and not on macOS, where the
system turns a Shift mouse wheel itself and a trackpad with Shift held stays
vertical. Native builds take it from `cfg!(target_os = "macos")`; rinch-web
sets it per wheel from `navigator.platform` (the browser does its own turning
for its default scroll; the setting is for a handler that reads
`scroll_deltas`, such as the node-graph canvas). The `onwheel` payload's
deltas are not turned.

**Smooth wheel scrolling** (#2287, `rinch/src/app/smooth_wheel.rs`, whose
module doc has the derivation; the curve itself is `app/scroll_curve.rs`). The shell turns winit's wheel into an event in
one place, `shell::rinch_runtime::wheel_platform_event`, for the main window
and DevTools alike: `LineDelta` → `MouseWheelLines`, `PixelDelta` →
`MouseWheel` (divided by the scale, #299). The `MouseWheel` arm takes the
`line_wheel` flag, and when it is set and smooth scrolling is on (the
default; `App::smooth_wheel_scroll`, `RinchApp::set_smooth_wheel_scroll`,
a thread-local default as `title_tooltips` has) the scroll write on each axis
becomes `SmoothWheelState::animate`: the same `wheel_scroll_target` picks the
container, at the notch, and an animation per (container, axis) starts toward
`offset + remainder + delta`, clamped to the range, or the running one is
retargeted by `delta` from its *target*. Everything before the scroll write —
`onwheel`, render surfaces, Shift-sideways, the text menu and tooltip a wheel
closes, the file-drag end — is the `MouseWheel`'s, unchanged.

- **The curve** (`ScrollCurve`) is a port of Chromium's
  `cc::ScrollOffsetAnimationCurve` for `ScrollType::kMouseWheel`:
  `DurationBehavior::kInverseDelta` (12 frames of 60 Hz up to 120 px, 6 from
  480 px, linear between) and `EaseInOutWithInitialSlope` —
  `cubic-bezier(0.42, 0.42 × slope, 0.58, 1)`. `UpdateTarget` starts a new
  segment at the current value with the slope that keeps the velocity, its
  duration the smaller of the new distance's and `VelocityBasedDurationBound`
  (2.5 × the remaining distance at the present velocity). A retarget whose
  segment would last under 10 ms lands at once (`kEpsilon` against
  `InSecondsF()`). Measured in
  Chromium 153 on Linux (Playwright's build, a non-precise wheel synthesised
  by `chrome.gpuBenchmarking.smoothScrollByXY(…, MOUSE_INPUT, …, false)` —
  CDP's `Input.dispatchMouseEvent` wheel is a *precise* one and Chrome does
  not animate it; `scrollTop` sampled every rAF): 40 px fits `ease-in-out`
  over 172 ms, 200 px over 154 ms, 600 px over 78 ms, each ~25 ms under the
  source's figure because Chromium takes the event-to-first-tick delay off
  the curve (`delayed_by`). rinch starts the curve when it handles the notch,
  so it uses the source's durations. The ease is `ease-in-out`, not an
  ease-out: Chrome's 40 px samples are 1, 3, 7, 13, 19, 26, 31, 36, 39, 40.
- **The frames** come from the `AboutToWait` clock (`tick_wheel_scroll`, after
  drag auto-scroll and before the resolve): each animation writes its curve's
  value through `scroll_vertically_by` / `scroll_horizontally_by` — the
  device-grid snap, the remainder, `mark_scrolled`'s damage, the `onscroll`
  (one per container per frame, read after both axes) — and the tick asks for
  a redraw while any runs and on the frame that lands. Then nothing: an idle
  loop asks for no frame. Time is the document's animation clock
  (`RinchDocument::animation_now_ms`, #2267), so a test pins it and steps it;
  the curves run on `SmoothWheelState::glide_now`, which moves by that
  clock's *forward* steps only, so a wall clock set back mid-glide (it is
  `SystemTime`) neither replays the curve backwards nor stalls it (review of
  #2290). The DevTools window's app is ticked as the main window's is: it
  takes the same event path, `AboutToWait` included (#2416 stage 3a).
  An embedded `RinchContext` ticks them in `update`, and `needs_update()` is
  true while one runs.
  No layout and no restyle per frame: `a_gliding_wheel_frame_repaints_the_
  scroller_and_lays_out_nothing` pins the frame's counters, which are a
  direct notch's less its hit test.
- **What ends one**: the offset is compared each frame with what the
  animation last wrote (`WheelAnimation::written`); anything else that moved
  it — `set_scroll_top`, a scrollbar drag, scroll-into-view (the editor's
  caret reveal), a keyboard scroll, a pixel wheel, a layout that clamped the
  range — wins, and the animation is dropped without writing. A scrollbar
  press on the container drops it too (`scrollbar_drag`), before the thumb
  moves, and so does a `lock_scroll` (#474) taken mid-glide that locks the
  container out (`scroll_locked_out`). Turning smooth scrolling off lands every running animation on its
  target at the next frame. A notch into a container whose animation is
  headed for its end moves nothing and does not chain (a browser latches the
  wheel to the animating scroller); once it has landed there, the next notch
  chains as a direct one does.
- **Not here**: the web (the browser scrolls, and smooths, by itself) and
  Android (its wheels are touch pans and flings, pixels). The
  reduced-motion preference (`rinch::prefers_reduced_motion`, #2209) does not
  turn the glide off; an app passes it to `smooth_wheel_scroll`.
- **Keyboard scrolls** (#2977) ride it too, on `CurveKind::Keyboard`: see
  `docs/internals/focus-and-keyboard.md`, "Keyboard scrolling".
- **Programmatic scrolls** (#2291) ride the same machinery: see "Smooth
  programmatic scrolls" below.

**Smooth programmatic scrolls** (#2291). CSS `scroll-behavior: smooth` is read
(`ComputedStyle::scroll_behavior_smooth`; Stylo parses it behind
`layout.unimplemented`). `NodeTree::scroll_behavior_smooth` answers for a box,
and for the page scroller (`<body>`) from `<html>`'s `computed_style`, which
the cascade stores like any element's (#3190). Every scroll write goes through `DomScroll::scroll_to_with(node, left,
top, ScrollBehavior)` (`set_scroll_top`/`set_scroll_left` call it with `Auto`;
`NodeHandle::scroll_to` passes one): a smooth write does not move the offset but
queues a `SmoothScrollRequest` (target, and the animation clock's time of the
write) in `ScrollState::smooth_scroll_requests`, newest per box and axis; an
instant write drops a pending one. `scroll_into_view::reveal` works out every
scroller's offset as if it jumped (an outer scroller is placed for the inner
ones' *final* offsets), then puts each smooth one back and queues its new
offset. `tick_wheel_scroll` starts the queued requests first
(`SmoothWheelState::animate_to`): a curve of `CurveKind::Programmatic` that
starts at the write's time (Chrome starts at the write, not the next frame), or
a retarget of whatever runs there, a wheel glide included. From there it is a
glide like a notch's — the same frames, the same "something else moved it"
cancel — except that the wheel switch does not apply (the page asked for it;
`set_smooth_programmatic_scroll` is its own switch, for #2209) and a
`lock_scroll` does not stop it (it keeps gestures off, not the app's writes).
`wheel_scroll_animating` is true while a request waits, so an embedder's
`needs_update` keeps turning. The curve was measured in Chrome 158 (headless, a
smooth `scrollTop` write, `scrollTop` sampled every rAF over CDP): 40 / 400 /
2500 px took 100 / 317 / 818 ms and 10 000 and 25 000 px both 1.48 s, so the
duration is `sqrt(|delta|)` frames of 60 Hz capped at 1.5 s; the ease is
`cubic-bezier(0.42, 0, 0, 1)` (1.1% RMS of the distance over the three runs;
CSS `ease` is 5.4%, the wheel's `ease-in-out` 24%), from the write. A typing
caret reveal in a smooth scroller animates in Chrome too (1800 px over about
700 ms), so the editor's goes the same way. rinch-web needs none of it:
`scroll_to_with` is `Element::scrollTo({behavior})` and the browser animates.
Pins: `rinch/tests/it/smooth_scroll_2291.rs` (the curve frame by frame, `auto`
unchanged, the duration cap, the explicit behaviours both ways, a retarget, the
switch, the root element's value for the page, a nested scroll-into-view) and
the curve's unit tests in `app/tests/scroll_curve_tests.rs` (Chrome's samples within 4%, the widest 3.5%).

Tests: `rinch/src/app/tests/smooth_wheel_2287_tests.rs` (the sampled curve at
100 Hz and idle after, `onscroll` per frame, a retarget keeping its speed,
pixel deltas direct, the switch, cancel by `scroll_top` and by a scrollbar
press, nested scrollers and chaining, typing in the editor mid-glide), the
curve's unit tests in `app/tests/scroll_curve_tests.rs`, and the perf scenario above.

Tests: `rinch/src/app/tests/element_wheel_tests.rs` (order, consumption stopping the
scroll, modifiers and sign, pinch, `target`, `can_scroll_toward`, Shift on
both platforms), `rinch/src/app/tests/wheel_scroll_chaining_tests.rs` (chaining,
one container per wheel, the device grid at 1.25, `lock_scroll`),
`rinch/src/app/tests/graph_canvas_wheel_tests.rs` (the canvas over scrollable node
bodies), and `rinch-web/tests/it/pointer/element_wheel.rs` (order, `defaultPrevented`,
line deltas, Ctrl, `target`, `can_scroll_toward` and its end) and
`rinch-web/tests/it/pointer/graph_canvas_wheel.rs`.

## Enter, leave and the window edge (`onmouseenter`/`onmouseleave`)

`onmouseenter`/`onmouseleave` (`data-onenter`/`data-onleave`) are the DOM's
`mouseenter`/`mouseleave` on **both backends** (#2671): an element is entered
when the pointer comes over it or any of its descendants and left when it is
over neither, so moving from an element into its descendant leaves nothing,
and moving between an element's children fires nothing on it. One move can
leave and enter several elements: every element of the old chain (the element
under the pointer and its ancestors) not in the new one leaves, **innermost
first**, then every element of the new chain not in the old one enters,
**outermost first**: Chrome 157's order, measured with real mouse input in
#2648 (a jump from a link to the innermost of three nested spans is
`leave:a3, leave:b3, enter:b2, enter:n1, enter:n2, enter:n3`). The handler ids
are read before any runs, so a handler that changes the tree does not change
who is told, and an element no longer in the document is not told.

- **Desktop** (`RinchApp::dispatch_enter_leave`, #2648) keeps the chain on the
  app (`hover_chain`), not walked from the tree's hovered node, which a
  removal clears. The element under the pointer is `shared_target`, the inline
  element in a paragraph's text.
- **Web** (`event_delegation::update_hover_chain`) keeps the chain of handler
  elements holding the pointer (`HOVER_CHAIN`), from the `pointermove`'s
  target up. Before #2671 it kept only the nearest element carrying a handler
  (`closest`), so moving from an element into a descendant with its own
  handler fired the element's leave, and a jump into a nested element entered
  only the innermost one.

**The mouse leaving the window** (#2672) leaves everything it was over, as
Chrome clears `:hover` and fires `mouseleave` when the mouse leaves the page.
Desktop: the shell turns winit's `PointerLeft` for the mouse into
`PlatformEvent::MouseLeft`, and `RinchApp::pointer_left_window` empties the
hover chain (`update_hover(None)`, so `:hover` styles such as `a:hover`
restyle), fires each element's leave innermost first, sends `MouseLeave` to a
render surface under the pointer, clears an editor's link and image hover,
and hides the `title` tooltip. `cursor_pos` keeps the last position, where a
release or a cancelled surface press with no move between is placed (not at
`(0, 0)`). **While a press holds the pointer** (`RinchApp::pointer_captured`:
a `Drag`, an element or scrollbar drag, a text or editor drag-select, a
surface's press, a right button's that outlives the left one's included) the leave waits (`left_while_captured`), as Chrome and
Firefox fire no `mouseleave` while the pointer is captured, and X11 and
Windows send `PointerLeft` with a button held: it is applied once nothing
holds the pointer (the release, or the heal of a missed one), unless a move
inside the window came first. Chrome applies it at the release too. Before, only the tooltip went, and
`:hover` stayed set until the pointer came back. A touch's or a pen's
`PointerLeft` with the press still down is a cancelled press (in a surface and
in the document), not this (#3981). Web: a `pointerout` whose `relatedTarget` is
`null` with `pointerType` `mouse` (the pointer went to nothing in this
document: out of the window, or into a frame) runs the same chain update with
no target; the browser clears CSS `:hover` itself. A `pointerout` to another
element of the page is only a move, and a touch or pen's `pointerout` on
lifting leaves the chain as it was. Embed: the host sends `MouseLeft` through
`RinchContext::update`, or calls `RinchContext::pointer_left()`. Pins:
`rinch/src/app/tests/inline_hover_2648_tests.rs`
(`the_mouse_leaving_the_window_clears_hover_and_leaves_innermost_first`) and
`rinch-web/tests/it/focus/enter_leave_2671.rs` (Chrome and Firefox).

**Content moving under a still mouse** (#2766). Chrome hit-tests again at
the pointer's last position after a layout or scroll, so an element a layout
slides under a resting pointer is entered and one slid away is left (the case
from deskrinch: a column of popups, the upper one closed, the lower one slid
up under the pointer and never heard `onmouseenter`). Desktop: the hover half
of the `MouseMove` arm is one function, `RinchApp::hover_at` (hit, `:hover`
via `update_hover`, `dispatch_enter_leave`, the cursor), and the
`AboutToWait` arm calls `RinchApp::rehover_still_pointer` after every resolve,
which runs `hover_at` at `cursor_pos` when the geometry moved since hover last
hit-tested: `NodeTree::geometry_epoch` (`layout_epoch`, moved by a layout pass
that can move a rect and by a removal, plus a scroll epoch moved by every
`mark_scrolled`) differs from `RinchApp::hover_epoch`, or the hovered element
left the document. A paint-only restyle, a transition or animation tick, or a
DOM write whose layout has not run moves neither, so those frames hit-test
nothing; a frame that moved something but not what is under the pointer pays
one hit test and finds the same element: no event, no `SetCursor` (it is sent
only when the shape changes, `hover_cursor`), no restyle, no frame (pinned by
`perf_regression_tests::pointer::a_relayout_under_a_still_pointer_costs_one_hit_test`).
When the element changed, `:hover` restyles and the frame is resolved there
and then, the leave and enter handlers run as for a move, the cursor follows,
and the `title` tooltip restarts its rest on the new element. Not looked at:
while the mouse is out of the window (`mouse_in_window`, cleared by
`MouseLeft` and by a move outside the viewport, so #2672's leave stands), when
the last move was a finger's or a pen's (no hover from touch; a pen leaving
its range sends no `MouseLeft`), and while a press holds the pointer
(`pointer_captured`, as Chrome sends no boundary events to others during a
capture), except one that may yet drag its draggable, which captures nothing in
Chrome (see "What to drag is looked up when the drag starts"). After the release, the next `AboutToWait` looks only if the
geometry moved meanwhile or a gesture showed a cursor of its own: the
grabbing hand of an element drag, the I-beam of a text-selection drag and a
borderless window's resize arrow clear `hover_cursor`, which also asks for a
look, so hover's cursor is sent again after a drop with no move. A drag that
moved nothing and showed no cursor of its own leaves hover as it was until
the next move. Each window is its own `RinchApp`, with its own
`cursor_pos`. Not followed: a transform a transition or animation moves (no
epoch moves), a render surface's enter/leave, and the editor's link and image
hover (both still move only on a real move). Web: the browser does all of
this itself.

**A removed hovered element.** A removal used to leave hover as it was:
freeing the hovered node cleared `hovered_node` with its ancestors still
`is_hovered`, and detaching it left `hovered_node` on a node whose parent chain
stops in the detached subtree, so the next `update_hover` never reached the
ancestors still in the document and their `:hover` stayed lit wherever the
pointer went. `RinchDocument::settle_detached_hover`, called by `hover_at`
before `update_hover`, moves `hovered_node` to the first element of the app's
`hover_chain` still in the document (Chrome moves its hover element to the
nearest ancestor in the document) and clears `is_hovered` on what left. And
`pointer_left_window` settles the same way before it clears hover (a node
removed in the turn the mouse leaves, or by a touch tap). And
`dispatch_enter_leave` tells no element that is not in the document
(`RinchDocument::is_in_document`): a detached one kept its attributes and,
until its scope is disposed, its handlers, and heard `onmouseleave`. Pins:
`rinch/src/app/tests/rehover_2766_tests.rs`.

## What a click at the release clicks (#3873)

A `data-rid` runs on the press, except where the press may still become
something else. Those clicks wait for the release: on desktop a link in
selectable text (`HeldLinkClick`) and a press on a draggable (`PendingDrag`);
on the web a press on a draggable (`WebDragState`) and a touch or pen tap in a
scroller (`PendingClick`). What they click is Chrome 158's answer, measured
with real mouse, pen and touch input:

| Between press and release | Mouse, pen | Touch |
|---|---|---|
| nothing, or a new text in the pressed element | the pressed element | the same |
| released on another element | the nearest common ancestor of the two | the one released on |
| the pressed element, or one it is in, was replaced or removed | nothing | what is there now |
| it was moved, or taken out and put back | nothing | what is there now |
| the control was disabled | nothing | nothing |

So a list row rendered again under a held mouse button is not clicked, and one
under a finger is. An element whose text alone changed is the same element.
A control disabled during the press stops a click whose *target* is in it: a
press on its label released outside it still clicks the card around both.

- **Desktop** (`rinch/src/app/click_target.rs`, `release_click_target`):
  `Interaction::press_target` is the pressed element, set before the press's
  own handlers run. rinch-dom forgets it whenever it or an ancestor leaves its
  parent (`NodeTree::forget_press_in`: every removal, move and bulk clear), so
  a moved or re-added element is told apart from one that stayed. The pointer's
  kind is `render_surface::current_pointer`'s; embed hosts and Android name
  none and get the mouse's rule. A finger that lifts more than 15 px away
  clicks nothing, as in Chrome.
- **Web** (`event_delegation/web_drag.rs`, `release_click_target`): the pressed
  element is asked `is_connected()` at the release, so one that was moved, or
  taken out and put back, **still clicks with a mouse or pen**, unlike Chrome
  and desktop. A link in selectable text clicks on the press there.

**A release only clicks (desktop).** What belongs to a press starts from a
press: a window drag (`data-drag-window`), a borderless window's resize edge,
an element drag, a context menu. The click walk (`click_claim`) is told whether
it is a press's or a release's, and at a release a `data-drag-window` is an
element like any other: a tab in a titlebar pressed near its edge and released
on the bare titlebar clicks what is above both, if anything, and moves no
window.

**The press settles the focus, once (desktop).** That is Chrome's order
(159, measured with real mouse and touch input), and the web's.

- **A mouse's or a pen's press** on a draggable moves the focus at once, as any
  other press does: `handle_click` runs with `ClickAt::HeldPress`, which is its
  focus part alone. A field, surface, `<select>` or focusable element under it
  takes the keyboard; otherwise what had it is blurred and its `onchange` runs,
  unless `data-nofocus` (or, for an editor, a `data-rid`) keeps it. **The
  release moves no focus.** So nothing that happens in between can matter to
  it: the pressed element replaced, moved or disabled, a drag, a cancel. A
  `focus()` the app calls during the press is applied after the press's own
  move, so it wins, from `onmousedown` (where Chrome's press would undo it) as
  from a timer.
- **A finger** may still pan or drag, and Chrome sends its whole press as it
  lifts, if it was a tap. So its press on a draggable moves no focus
  (`PendingDrag::focus_waits`), and the lift settles it by the same code, on
  what is under it then. What the app focused meanwhile is blurred like
  anything else, as in Chrome. A drag, a cancel or a lift too far away moves
  none. Elsewhere a finger's press is a press like the mouse's.
- **What is not focus and could end in a drag still waits**: a surface's press,
  a `<select>`'s list, a text selection. `press_work_stands` lets it run only
  while the element pressed is still the one at the press point, and the list
  only while its `<select>` still has the keyboard.

- **An element that takes no focus** passes the press on to the nearest one
  around it that does. A disabled `<select>` is one, like a disabled
  `<button>`: what had the keyboard is blurred, or a focusable box around the
  control takes it, or `data-nofocus` keeps it. In a component a node view
  draws, the element around it is the editor: a press there that focuses
  nothing of the component's own leaves a focused editor the keyboard
  (`RinchApp::point_is_in_editor`), whatever the button and whether or not it
  drags. An editable editor that did not have the keyboard takes it, ahead of a
  focusable wrapper around it, its selection where it was, as in Chrome
  (#3980).

**What to drag is looked up when the drag starts (desktop).** The press's
`onchange` may rebuild the card under the pointer, and the new one has no box
until a layout. So `PendingDrag` holds the press point and no element. Once the
pointer has moved `DRAG_THRESHOLD`, `RinchApp::start_dom_drag` lays the page
out and drags the draggable at the press point, as Chrome 159 does (measured):

| The press's `onchange`, or anything before the drag starts | Dragged |
|---|---|
| rebuilt the card | the new card |
| removed it, or made it `draggable="false"` | the draggable around it, if any |
| disabled it | the card: `disabled` stops no drag |
| moved the page under the pointer | what is at the press point now |
| rebuilt a row whose grip shows only on `.row:hover` | the new grip |

The press's own `onmousedown` may be what rebuilds the draggable (#3980): then
the press still waits for a drag or a release (`was_on_draggable` in
`on_primary_press`), and the new one is dragged. On the web
`activate_web_drag` looks up what replaced a source that left the document. A
handler that puts a draggable where there was none has it dragged too (#3994):
the press makes its click as it would have, and if its element is gone and
something else is at the point (`press_was_rebuilt`), and nothing else holds the
pointer, it also arms a `PendingDrag` with `clicked` set, whose release clicks
nothing. The layout is the drag's own, past the threshold. Chrome makes no click
in that case; rinch's `onclick` runs at the press and stays. A draggable replaced
with plain text starts no text selection, as in Chrome 159.

**A scrollbar's mouse events are its scroller's** (#3996, Chrome 159, classic and
overlay bars). Both press functions look the bar up once (`scrollbar_at`), before
`data-onmousedown`, which is dispatched from the scroller and not from the content
the bar is painted over; the inner scroller for the inner bar. The scroller is the
press's `press_target`. The release of a held thumb is dispatched from it too,
wherever the pointer is, unless it was taken out of its place since; any other
release goes to the bar under the pointer if there is one, else to the element
(the bar is looked for only when an `onmouseup` is there to hear it).
Only if a handler ran is the bar looked up again (`scrollbar_after_handler`). When
its scroller is gone, the press is over: no scroll, click, focus or context menu
for what is behind or new there. (Chrome moves the focus in that case and offers a
menu on what is there now.) A middle press does not scroll by the bar as Chrome's
does, so its release goes to what is under the pointer.

For the last row the new row must be `:hover` before anything is looked up in
it, and no move has gone over it. `RinchApp::settle_hover_for_drag` hovers the
press point after that layout, if a box moved or the hovered element left the
document since hover last looked (`hover_is_stale`), and lays out once more if
that restyled anything. While the button is held and the drag has not started,
`rehover_still_pointer` does the same after each frame, at the press point (not
a finger's, which hovers nothing), so the new grip shows and the cursor
follows, as in Chrome. A mouse flicked out of
the row before the drag starts still drags the grip; Chrome hovers where the
mouse went first, hides the grip and drags nothing. The click at the release
needs none of this: it starts from the element pressed, and is no click once
that was replaced.

With nothing to drag, the press stays a click's alone (`PendingDrag::may_drag`):
its release still clicks by the table above, and Escape is the app's. The ghost, the anchor and
`ondragstart`'s element box are all taken from the element found then.

Pins: `rinch/src/app/tests/release_click_target_tests.rs` (the table, in
selectable text and in a draggable; the titlebar), `release_focus_tests.rs`
beside it (who has the keyboard afterwards), `rebuilt_draggable_tests.rs` (what
is dragged),
`editor_node_view_tests::a_press_in_a_view_that_focuses_nothing_leaves_the_editor_the_keyboard`,
`rinch-dom/tests/it/dom_lifecycle/press_target_tests.rs`,
`rinch-web/tests/it/pointer/draggable_child_click_2133.rs`.

## A click on a disabled control (#3772, #3945)

A click on a disabled `<button>`, `<input>`, `<select>` or `<textarea>`, or
on anything inside one, stops at the control: neither its own `data-rid` nor
one above it runs. One *inside* it does: a span's, a link's (which is
followed), a nested button's. Measured in Chrome 159 with a real mouse and
touch: the elements below the control get the `click`, and the control,
everything above it and the document do not, in either phase. A disabled `<fieldset>` is not such a control: a click
on its box, its legend's text or the text in its body reaches its handlers
and those above, and its first legend's controls are enabled. Neither is a
`data-disabled` element, nor a `<div disabled>`, which is not disabled at all
(#3874).

A click held for the release looks for its handler then, so a control
disabled between the two stops it (#3873; previous section).

The rule is `rinch_dom::node_blocks_click` (one node), asked of each node on
the way up to a handler (`click_handler_from`), on every click path: the
pointer path's claim (`click_target::click_claim`; `click_handling.rs` asks
`click_is_kept_from(tree, target, handler)` after a blurred field's commit,
since that commit may disable the button), Enter and Space on a focused node
(`activate_focused_node`), a label's click of its control, and the
accessibility tree's `Click` (`rinch_a11y`'s offer, then the shell's walk).
Chrome does not stop a click from the keyboard or a script at the control;
rinch does, so that every way to click an element agrees. The handler each walk stops at is
`rinch_dom::live_click_handler`: a `data-rid` naming a handler still
registered (a freed one, #141, is walked past). `rinch-web` runs a
`data-rid` on `pointerdown`, which Chrome does dispatch on a disabled
control, so `nearest_live_rid` ends at
`button:disabled, input:disabled, select:disabled, textarea:disabled`, the
browser's own `:disabled` for the same four tags (rinch's `data-disabled`
has no web reader). Pins: `app/tests/disabled_click_3772_tests.rs`,
`rinch-web/tests/it/pointer/disabled_click_3772.rs`.

## Double click (`ondblclick`, #3341)

`rsx!` writes `ondblclick` to `data-ondblclick`, a `Fn()` handler.

- **Web** (`rinch-web/src/event_delegation/dblclick.rs`): a document listener for the browser's own `dblclick`, run through `dispatch_mouse_attr` from the event's deep target (the nearest live `data-ondblclick` up, the click context from the event). The browser does the counting, with the platform's double-click time and distance, and targets the click's target; rinch adds nothing.
- **Desktop** (`rinch/src/app/dblclick.rs`): winit reports presses with no click count, so the count is rinch's: the left `MouseDown` arm counts a press within 500 ms (rinch's clock, virtual under `TestApp`) and 5 px of the last as the next of a run, cycling 1, 2, 3 (the count that selects a word or a paragraph in text). The general (non-left) `MouseDown` arm zeroes the count, so another button's press ends a run, as Chrome counts per button. Chrome's `detail` keeps rising past 3, so its fifth press of one fast run is no `dblclick`; rinch's wraps and fires a second one there. `arm_dblclick` keeps the second press's target (`move_target`) in `RinchApp::dblclick_press`; any other left press clears it, and so does the non-left arm, beside its `click_count = 0` (#3362): a right or middle press made while the second left press is held cancels the double click, wherever it lands and whether its release comes before the left one or after. That is Chrome's answer (159, measured with Playwright driving the real engines: left click, left down, right or middle down and up, left up gives a left `mouseup` with `detail` 0 and no `click` or `dblclick`; with the right still held at the left release, a `click` with `detail` 1 and no `dblclick`). Firefox 162 counts each button apart and fires `click` and `dblclick` with `detail` 2 in every one of those cases. On the web rinch hears whatever the engine fires, so each browser keeps its own answer; a wasm test cannot pin it, since an untrusted event makes no `dblclick`. The desktop runs `click` on the press, so only the `dblclick` can follow Chrome there. The left `MouseUp` arm takes it **before** it ends the drags (`take_dblclick_press`: an active element drag or a scrollbar drag means the press was no click) and dispatches **after** the drag-and-drop block, so a draggable whose drag never started, which clicks on the release, has run that click first. The order is Chrome's: `click`, `click`, `dblclick`. The target is the nearest common inclusive ancestor of the pressed and released elements, the DOM's click target; node ids are generation-checked, so a pressed element the second click's handler discarded resolves to nothing, and one it detached but kept (`remove`, a captured handle's branch) shares no ancestor with the release; either way the released element stands for it. From there `dispatch_mouse_attr_at` walks to the nearest live handler. `release_press_gestures` (a pointer cancel, a healed missed release) disarms it. Focus and text-selection requests the handler posts are drained as a click's are.

Not done: the desktop's 500 ms and 5 px are fixed, not read from the platform's double-click settings (winit exposes none). Pins: `rinch/tests/it/dblclick_3341.rs` (order, nearest handler, common ancestor, timeout, triple click, right button, a right press between two left ones, a right or middle press or one on another element during the held second press (#3362), drags, a discarded and a detached pressed element) and `rinch-web/tests/it/pointer/dblclick_3341.rs`.

## `title` tooltips (desktop)

An element with a non-empty `title` (the nearest one up the tree; a `title=""`
or white-space-only one on a nearer element means none) shows a tooltip after
the pointer rests 500 ms over it (#1646, `app/title_tooltip.rs`,
`rinch_dom::paint::tooltip`). It is **not a DOM node**: a
`rinch_dom::paint::tooltip::Tooltip` is shaped once (Parley, the theme's
`--rinch-font-family` else `sans-serif`, 12px) and painted after the document
by `build_pixels` / `build_scene`, its framebuffer rect added to the frame's
damage by hand like the inspect highlight's (`TitleTooltipState::last_rect`),
so showing or hiding it runs no style, layout or IFC pass (pinned by
`title_tooltip_tests::showing_it_repaints_its_rect_and_lays_out_nothing`).
Colours: `--rinch-color-surface` / `-text` / `-border` read off `<body>`'s
custom properties, light fallbacks without the theme. The hover arm calls
`note_title_tooltip_move` with the move's shared target (the inline element
under the pointer in a paragraph's text, #2648; restarting the rest timer
on every move); a document with no `title` pays one read of
`ElementCounts::title_sources` (counted by `set_attribute`/`remove_attribute`,
like `mousemove_handlers`). `AboutToWait` runs `tick_title_tooltip`, which
shows a due one and follows a shown one's `title` (changed: re-shaped; removed
or detached: hidden). The deadline is the second timed wake:
`RinchApp::title_tooltip_deadline` is folded into the desktop shell's
`WaitUntil` (with the caret blink) and into `RinchContext::next_wake`. Placed
below-right of the pointer (+10, +20), flipped left / above to stay in the
window. Hidden by a move onto another source, `MouseDown`, `MouseWheel`,
`KeyDown` (these three also suppress it until the pointer reaches another
`title`), `PointerCancel`, `Resized`, `WindowFocus(false)`, a file hover, the
mouse leaving the window (`PlatformEvent::MouseLeft`, which the shell sends on
winit's `PointerLeft` for the mouse), and any drag. Off on
Android; `App::title_tooltips(bool)` (a thread-local default read when the
window's `RinchApp` is made) and `RinchApp::set_title_tooltips`. Embed: the
host sends `MouseLeft` through `update`, or calls `RinchContext::pointer_left()`,
which does the same at once.
A hide pushes `RequestRedraw` itself (a lone Shift press must repaint). SVG
follows Chrome 155: an SVG element's `title` attribute is ignored and its first
`<title>` child's text is its title (`paint::tooltip::own_title`); only the
`<svg>` root is reached, since hit testing does not enter shapes.
`title_sources` also counts every `<title>` element created. Not on
`rinch-web` (the browser draws its own). Components declare no `title` prop, so
it goes on an HTML element.

**The link a click went through** (`click_link`, rinch-html): a pointer
click's dispatch publishes the `href` of the nearest `<a href>` between the
pressed element and the element whose `data-rid` runs (that element
included), and clears it once the handler returns. Desktop records it in the
claim walk (`click_handling.rs`, the same walk that finds the `data-rid`) and
passes it to `dispatch_rid_click`; the web takes `closest("a[href]")` from
the event's target, kept only inside the handler's element
(`event_delegation::dispatch_click_at`). A keyboard activation and a label's
forwarded click publish none. `rinch_html::HtmlView` puts one handler on the
whole document and calls its `onlink` with it. Pins:
`crates/rinch/src/app/tests/click_link_tests.rs`.
