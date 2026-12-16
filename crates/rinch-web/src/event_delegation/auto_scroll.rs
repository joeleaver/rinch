//! Scrolling the container under an element drag near its edge.

use super::*;

// ── Drag auto-scroll ──────────────────────────────────────────────────────────
//
// While an element drag is active and its pointer rests in the band along an
// edge of a scroll container under it, that container scrolls a frame at a
// time from `requestAnimationFrame`, at the speed
// `events::drag_auto_scroll_velocity` gives (the curve desktop's `AboutToWait`
// tick uses), and the drag target under the still pointer is resolved again
// after each frame that scrolled, so the row arriving under it hears
// `data-ondragenter`/`data-ondragover`. Each axis on its own (#2091): the
// nearest container that can move vertically toward a top/bottom band, and the
// nearest that can move horizontally toward a left/right band. The loop stops
// itself when the pointer is in no band (a pointer move starts it again) and
// when the drag ends. The browser's own `scroll` event carries
// `data-onscroll`.

/// The two scroll axes, as the auto-scroll loop keeps them apart.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScrollAxis {
    Vertical,
    Horizontal,
}

/// One axis of the frame loop: what a frame's delta left below a whole pixel
/// (`scrollTop`/`scrollLeft` are written in whole pixels through web-sys, and a
/// slow band must still add up), and a container a frame's write did not move
/// with the direction it was written in: it is at its end that way, whatever
/// its sizes say (#1592: `scrollHeight` and `clientHeight` are rounded, so at a
/// fractional device scale a list can stop short of `scrollHeight -
/// clientHeight` by more than any fixed slack). Later frames skip it in that
/// direction, so the loop moves on up the chain or stops. Cleared when the
/// loop stops, and by a pointer move.
#[derive(Clone, Default)]
struct AxisLoop {
    remainder: f64,
    stuck: Option<(web_sys::Element, f32)>,
}

/// The frame loop of a drag auto-scroll in flight.
struct AutoScrollLoop {
    /// The pending `requestAnimationFrame` handle.
    handle: i32,
    /// The timestamp of the last frame that scrolled, in ms; `None` before the
    /// first.
    last: Option<f64>,
    vertical: AxisLoop,
    horizontal: AxisLoop,
}

thread_local! {
    static AUTO_SCROLL: std::cell::RefCell<Option<AutoScrollLoop>> =
        const { std::cell::RefCell::new(None) };
    /// The one frame callback every auto-scroll frame is scheduled with.
    static AUTO_SCROLL_FRAME: Closure<dyn FnMut(f64)> =
        Closure::wrap(Box::new(drag_auto_scroll_frame) as Box<dyn FnMut(f64)>);
}

/// Schedule `drag_auto_scroll_frame` with `requestAnimationFrame`.
fn request_auto_scroll_frame() -> Option<i32> {
    let win = web_sys::window()?;
    AUTO_SCROLL_FRAME
        .with(|cb| win.request_animation_frame(cb.as_ref().unchecked_ref()))
        .ok()
}

/// Start the auto-scroll frame loop unless it is running. Called after every
/// pointer move of an active drag; cheap when the loop is already scheduled.
pub(super) fn ensure_drag_auto_scroll() {
    // A move while the loop runs lets a `stuck` container be tried again: its
    // content may have grown since (a list loading more rows).
    let running = AUTO_SCROLL.with(|a| {
        a.borrow_mut()
            .as_mut()
            .map(|r| {
                r.vertical.stuck = None;
                r.horizontal.stuck = None;
            })
            .is_some()
    });
    if running {
        return;
    }
    let Some(handle) = request_auto_scroll_frame() else {
        return;
    };
    AUTO_SCROLL.with(|a| {
        *a.borrow_mut() = Some(AutoScrollLoop {
            handle,
            last: None,
            vertical: AxisLoop::default(),
            horizontal: AxisLoop::default(),
        })
    });
}

/// Start the auto-scroll loop if a drag is active (the page scroll lock was
/// released: a list it had locked out may be under a still pointer).
pub(crate) fn restart_drag_auto_scroll_if_dragging() {
    if WEB_DRAG.with(|d| d.borrow().as_ref().is_some_and(|s| s.active)) {
        ensure_drag_auto_scroll();
    }
}

/// Stop the auto-scroll frame loop. Idempotent.
pub(super) fn stop_drag_auto_scroll() {
    if let Some(running) = AUTO_SCROLL.with(|a| a.borrow_mut().take())
        && let Some(win) = web_sys::window()
    {
        let _ = win.cancel_animation_frame(running.handle);
    }
}

/// Whether the drag auto-scroll frame loop is scheduled (tests).
#[doc(hidden)]
pub fn __drag_auto_scroll_running() -> bool {
    AUTO_SCROLL.with(|a| a.borrow().is_some())
}

/// The element a drag's pointer at `at` (its `y` for the vertical axis, its
/// `x` for the horizontal) over `hit` auto-scrolls on `axis`, and how fast: the
/// nearest ancestor of `hit` (or `hit`) with a computed `overflow-y` (`-x`) of
/// `auto`/`scroll` and content longer than its box on that axis, or the
/// document's scrolling element, that has the pointer in one of its bands and
/// can still move toward that band's edge, and is not locked out by a
/// `lock_scroll` overlay ([`crate::web_document::scroll_locked_out`]). Bands
/// are measured on the part of the box inside the viewport; the scrolling
/// element's on the viewport. Clipping by an outer scroller is not taken into
/// account.
///
/// `stuck` is a container a frame found at its end in one direction; it is
/// not picked for that direction.
fn drag_auto_scroll_container(
    hit: &web_sys::Element,
    axis: ScrollAxis,
    at: f32,
    stuck: Option<&(web_sys::Element, f32)>,
) -> Option<(web_sys::Element, f32)> {
    let win = web_sys::window()?;
    let doc = win.document()?;
    let vertical = axis == ScrollAxis::Vertical;
    let viewport = if vertical {
        win.inner_height().ok()?.as_f64()? as f32
    } else {
        win.inner_width().ok()?.as_f64()? as f32
    };
    let scrolling = doc.scrolling_element();
    // The offset read unrounded (web-sys's getters are `i32`) against a range
    // of rounded sizes, with a pixel of slack: at a fractional device scale
    // the browser keeps the offset on the device grid, and a container whose
    // last fraction is out of reach must count as at its end, or the loop
    // spins there and the page never takes over. The slack is not enough on
    // its own (both sizes are rounded); a write that moves nothing marks the
    // container `stuck`, which is what ends the loop in every case. A
    // right-to-left container's `scrollLeft` runs from `-range` to 0.
    let can_move = |el: &web_sys::Element, velocity: f32| {
        if stuck.is_some_and(|(s, v)| same_element(s, el) && same_direction(*v, velocity)) {
            return false;
        }
        let (offset, min, max) = if vertical {
            (
                scroll_offset_f64(el, ScrollAxis::Vertical),
                0.0,
                f64::from(el.scroll_height() - el.client_height()),
            )
        } else {
            let range = f64::from(el.scroll_width() - el.client_width());
            let rtl = win
                .get_computed_style(el)
                .ok()
                .flatten()
                .is_some_and(|s| s.get_property_value("direction").as_deref() == Ok("rtl"));
            let offset = scroll_offset_f64(el, ScrollAxis::Horizontal);
            if rtl {
                (offset, -range, 0.0)
            } else {
                (offset, 0.0, range)
            }
        };
        (velocity < 0.0 && offset > min + 1.0) || (velocity > 0.0 && offset < max - 1.0)
    };
    let overflow_property = if vertical { "overflow-y" } else { "overflow-x" };
    // The page scrolls on this axis unless the viewport's overflow hides it:
    // `<html>`'s computed value, or `<body>`'s when `<html>` is `visible` (it
    // propagates to the viewport). A `scrollTop`/`scrollLeft` write ignores
    // `overflow: hidden`, so a page that hides its sideways overflow would
    // otherwise slide during a drag near the window's edge (desktop asks
    // `scrolls_x`/`scrolls_y`).
    let page_scrolls = {
        let value = |el: Option<web_sys::Element>| -> String {
            el.and_then(|el| win.get_computed_style(&el).ok().flatten())
                .and_then(|style| style.get_property_value(overflow_property).ok())
                .unwrap_or_default()
        };
        let html = value(doc.document_element());
        let viewport = if html == "visible" || html.is_empty() {
            value(doc.body().map(Into::into))
        } else {
            html
        };
        !matches!(viewport.as_str(), "hidden" | "clip")
    };
    let mut node = Some(hit.clone());
    while let Some(el) = node {
        let is_scrolling = scrolling.as_ref().is_some_and(|s| same_element(s, &el));
        let longer = if vertical {
            el.scroll_height() > el.client_height()
        } else {
            el.scroll_width() > el.client_width()
        };
        let scrolls = (is_scrolling && page_scrolls)
            || (!is_scrolling
                && longer
                && win
                    .get_computed_style(&el)
                    .ok()
                    .flatten()
                    .is_some_and(|style| {
                        matches!(
                            style
                                .get_property_value(overflow_property)
                                .unwrap_or_default()
                                .as_str(),
                            "auto" | "scroll"
                        )
                    }));
        // A page under a `lock_scroll` overlay, and any container outside the
        // overlay, is not scrolled: desktop's rule (`scroll_locked_out`). A
        // `scrollTop` write ignores `<html>`'s `overflow: hidden`.
        if scrolls && !crate::web_document::scroll_locked_out(&el) {
            let (start, end) = if is_scrolling {
                (0.0, viewport)
            } else {
                let rect = el.get_bounding_client_rect();
                let (start, end) = if vertical {
                    (rect.top(), rect.bottom())
                } else {
                    (rect.left(), rect.right())
                };
                ((start as f32).max(0.0), (end as f32).min(viewport))
            };
            let velocity = events::drag_auto_scroll_velocity(at, start, end);
            if velocity != 0.0 && can_move(&el, velocity) {
                return Some((el, velocity));
            }
        }
        if is_scrolling {
            return None;
        }
        node = el.parent_element();
    }
    // `hit` was outside the scrolling element's subtree (it never is in a
    // document; kept so a detached hit still ends here).
    let el = scrolling?;
    if !page_scrolls || crate::web_document::scroll_locked_out(&el) {
        return None;
    }
    let velocity = events::drag_auto_scroll_velocity(at, 0.0, viewport);
    (velocity != 0.0 && can_move(&el, velocity)).then_some((el, velocity))
}

/// `Element.scrollTop` / `scrollLeft` unrounded (web-sys's getters are `i32`).
fn scroll_offset_f64(el: &web_sys::Element, axis: ScrollAxis) -> f64 {
    let (name, rounded) = match axis {
        ScrollAxis::Vertical => ("scrollTop", el.scroll_top()),
        ScrollAxis::Horizontal => ("scrollLeft", el.scroll_left()),
    };
    js_sys::Reflect::get(el, &name.into())
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or_else(|| f64::from(rounded))
}

/// Whether two velocities point the same way.
fn same_direction(a: f32, b: f32) -> bool {
    (a < 0.0) == (b < 0.0)
}

/// Scroll one axis of one frame: `container` by `velocity` for `step`
/// seconds, on top of `state`'s remainder. Answers whether it moved, and the
/// axis state for the next frame.
fn auto_scroll_axis(
    container: &web_sys::Element,
    axis: ScrollAxis,
    velocity: f32,
    step: f32,
    state: AxisLoop,
) -> (bool, AxisLoop) {
    let precise = state.remainder + f64::from(velocity * step);
    let whole = precise.trunc();
    let before = scroll_offset_f64(container, axis);
    if whole != 0.0 {
        match axis {
            ScrollAxis::Vertical => container.set_scroll_top(container.scroll_top() + whole as i32),
            ScrollAxis::Horizontal => {
                container.set_scroll_left(container.scroll_left() + whole as i32)
            }
        }
    }
    let moved = scroll_offset_f64(container, axis) != before;
    // A write that moved nothing: the container is at its end this way.
    let stuck = if whole != 0.0 && !moved {
        Some((container.clone(), velocity))
    } else {
        state.stuck
    };
    (
        moved,
        AxisLoop {
            remainder: precise - whole,
            stuck,
        },
    )
}

/// One auto-scroll frame: scroll the containers under the drag's pointer by
/// their bands' speed times the time since the last frame, resolve the drag
/// target again if that moved anything, and schedule the next frame — or stop
/// when there is no active drag or its pointer is in no band. No `WEB_DRAG` or
/// `AUTO_SCROLL` borrow is held across a DOM call or a handler.
fn drag_auto_scroll_frame(timestamp: f64) {
    let drag = WEB_DRAG.with(|d| {
        d.borrow()
            .as_ref()
            .filter(|s| s.active)
            .map(|s| (s.source.clone(), s.cursor))
    });
    let Some((source, (x, y))) = drag else {
        AUTO_SCROLL.with(|a| *a.borrow_mut() = None);
        return;
    };
    let Some((last, vertical, horizontal)) = AUTO_SCROLL.with(|a| {
        a.borrow()
            .as_ref()
            .map(|r| (r.last, r.vertical.clone(), r.horizontal.clone()))
    }) else {
        return; // stopped since this frame was scheduled
    };
    let hit = element_from_point(x, y);
    let pick_v = hit.as_ref().and_then(|hit| {
        drag_auto_scroll_container(hit, ScrollAxis::Vertical, y, vertical.stuck.as_ref())
    });
    let pick_h = hit.as_ref().and_then(|hit| {
        drag_auto_scroll_container(hit, ScrollAxis::Horizontal, x, horizontal.stuck.as_ref())
    });
    if pick_v.is_none() && pick_h.is_none() {
        AUTO_SCROLL.with(|a| *a.borrow_mut() = None);
        return;
    }
    let elapsed = last.map(|then| ((timestamp - then) / 1000.0) as f32);
    let step = events::drag_auto_scroll_step(elapsed);
    let mut moved = false;
    let vertical = match &pick_v {
        Some((container, velocity)) => {
            let (m, next) =
                auto_scroll_axis(container, ScrollAxis::Vertical, *velocity, step, vertical);
            moved |= m;
            next
        }
        None => vertical,
    };
    let horizontal = match &pick_h {
        Some((container, velocity)) => {
            let (m, next) = auto_scroll_axis(
                container,
                ScrollAxis::Horizontal,
                *velocity,
                step,
                horizontal,
            );
            moved |= m;
            next
        }
        None => horizontal,
    };
    let Some(handle) = request_auto_scroll_frame() else {
        AUTO_SCROLL.with(|a| *a.borrow_mut() = None);
        return;
    };
    AUTO_SCROLL.with(|a| {
        *a.borrow_mut() = Some(AutoScrollLoop {
            handle,
            last: Some(timestamp),
            vertical,
            horizontal,
        })
    });
    if moved {
        process_drag_target(&source, element_from_point(x, y), x, y);
    }
}
