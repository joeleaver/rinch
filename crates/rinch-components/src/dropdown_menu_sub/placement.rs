//! Measuring the flyout and placing it beside its row: flip, shift and the
//! height cap, and following the row, the content and the window while open.

use super::*;

/// What one open measured: the flyout's size, the origin of its containing
/// block, the offset and the first row's inset.
#[derive(Clone, Copy, Default)]
struct Measured {
    w: f32,
    h: f32,
    origin: (f32, f32),
    offset: f32,
    inset: f32,
}

#[derive(Default)]
pub(super) struct Placement {
    waiting: bool,
    measured: Option<Measured>,
    anchor: Option<ElementBounds>,
    /// The size the flyout has as placed: a different one later is its
    /// content changing, and it is measured again (review of #2216).
    placed_size: Option<(f32, f32)>,
    /// The window's size when it was placed, read from the sentinel (a
    /// `100vw` x `100vh` fixed box): a different one is a window resize. Not
    /// `viewport_size()`, which on the web is `clientWidth` and shrinks when
    /// a page scrollbar appears (second review of #2216).
    window: Option<(f32, f32)>,
    /// The display-scale generation it was placed at
    /// ([`rinch_core::events::display_scale_changes`]): a later one is a
    /// display change, closed like a resize (Chrome closes its menus on any).
    scale_gen: Option<u64>,
}

/// Measure the flyout as it stands at `left`/`top` 0 and place it.
fn measure_and_place(sub: &Sub) -> bool {
    let Some(f) = rect(&sub.flyout) else {
        return false;
    };
    if f.width <= 0.0 && f.height <= 0.0 {
        return false;
    }
    let (Some(probe), Some(root)) = (rect(&sub.probe), rect(&sub.root)) else {
        return false;
    };
    let inset = sub
        .flyout
        .children()
        .into_iter()
        .filter(|c| c.tag_name().is_some())
        .find_map(|c| rect(&c).filter(|r| r.width > 0.0 || r.height > 0.0))
        .map(|r| r.y - f.y)
        .unwrap_or(0.0);
    let m = Measured {
        w: f.width,
        h: f.height,
        origin: (f.x, f.y),
        offset: probe.x - root.x,
        inset,
    };
    sub.placement.borrow_mut().measured = Some(m);
    place(sub, m)
}

/// Where the flyout goes, in viewport px: `(x, y, flipped, cap)`. A flyout
/// wider than the window is placed at the margin; [`place`] narrows it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn decide(
    row: ElementBounds,
    panel: ElementBounds,
    size: (f32, f32),
    viewport: (f32, f32),
    offset: f32,
    inset: f32,
    flip: bool,
    shift: bool,
) -> (f32, f32, bool, Option<f32>) {
    let (w, h) = size;
    let (vw, vh) = viewport;
    let right = panel.x + panel.width + offset;
    let left = panel.x - offset - w;
    let fits_right = right + w <= vw;
    let fits_left = left >= 0.0;
    let flipped = flip && !fits_right && (fits_left || panel.x > vw - (panel.x + panel.width));
    let mut x = if flipped { left } else { right };
    let mut y = row.y - inset;
    let mut cap = None;
    if shift {
        if w > vw - 2.0 * EDGE_MARGIN {
            x = EDGE_MARGIN;
        } else if x + w > vw {
            x = vw - EDGE_MARGIN - w;
        } else if x < 0.0 {
            x = EDGE_MARGIN;
        }
        if h > vh - 2.0 * EDGE_MARGIN {
            y = EDGE_MARGIN;
            cap = Some(vh - 2.0 * EDGE_MARGIN);
        } else if y + h > vh {
            y = vh - EDGE_MARGIN - h;
        } else if y < 0.0 {
            y = EDGE_MARGIN;
        }
    }
    (x, y, flipped, cap)
}

fn place(sub: &Sub, m: Measured) -> bool {
    let (Some(viewport), Some(row)) = (sub.root.viewport_size(), rect(&sub.trigger)) else {
        return false;
    };
    let panel = parent_panel(sub).and_then(|p| rect(&p)).unwrap_or(row);
    sub.placement.borrow_mut().anchor = Some(row);
    let (x, y, flipped, cap) = decide(
        row,
        panel,
        (m.w, m.h),
        viewport,
        m.offset,
        m.inset,
        sub.opts.flip,
        sub.opts.shift,
    );
    if flipped {
        sub.root.add_class(LEFT_CLASS);
    } else {
        sub.root.remove_class(LEFT_CLASS);
    }
    // No width is pinned: placed where it fits, a fixed box's shrink-to-fit
    // width is its content's, and a row that grows widens it (and is then
    // measured again). Only one wider than the window is narrowed.
    let mut style = format!(
        "left: {}px; top: {}px;",
        px(x - m.origin.0),
        px(y - m.origin.1)
    );
    let mut placed = (m.w, m.h);
    if sub.opts.shift && m.w > viewport.0 - 2.0 * EDGE_MARGIN {
        let w = (viewport.0 - 2.0 * EDGE_MARGIN).max(0.0);
        style.push_str(&format!(" width: {}px;", px(w)));
        placed.0 = w;
    }
    if let Some(cap) = cap {
        style.push_str(&format!(" max-height: {}px; overflow-y: auto;", px(cap)));
        placed.1 = cap;
    }
    sub.flyout.set_attribute("style", &style);
    {
        let mut p = sub.placement.borrow_mut();
        p.placed_size = Some(placed);
        p.window = window_size(sub);
        p.scale_gen = Some(rinch_core::reactive::untracked(|| {
            rinch_core::events::display_scale_changes(sub.root.doc_key())
        }));
    }
    true
}

fn px(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// The window's size, as the sentinel's box gives it (`None` while it has
/// none).
fn window_size(sub: &Sub) -> Option<(f32, f32)> {
    rect(&sub.sentinel)
        .filter(|r| r.width > 0.0 && r.height > 0.0)
        .map(|r| (r.width, r.height))
}

/// Put the flyout back at `left`/`top` 0 and measure it again: now when the
/// layout is current (web), else after the next one.
fn remeasure(sub: &Sub) {
    {
        let mut p = sub.placement.borrow_mut();
        p.placed_size = None;
        p.waiting = false;
    }
    sub.flyout.set_attribute("style", "left: 0px; top: 0px;");
    sub.root.remove_class(LEFT_CLASS);
    let placed = !sub.root.layout_pending() && measure_and_place(sub);
    if !placed {
        sub.placement.borrow_mut().waiting = true;
    }
}

/// Measure and place the flyout on each open; follow the row while open;
/// measure again when its content changes size; close (or place again) on a
/// window resize.
pub(super) fn arm_placement(sub: &Rc<Sub>) {
    let weak: Weak<Sub> = Rc::downgrade(sub);
    let opened = sub.opened;
    let was_open = Cell::new(false);
    Effect::new(rinch_core::leftovers::runs_again(move || {
        let open = opened.get();
        let rising = open && !was_open.get();
        was_open.set(open);
        if !rising {
            return;
        }
        let Some(sub) = weak.upgrade() else {
            return;
        };
        let pending = sub.root.layout_pending();
        if !pending && sub.root.viewport_size().is_none() {
            // No geometry (the mock document): nothing to place.
            return;
        }
        *sub.placement.borrow_mut() = Placement::default();
        remeasure(&sub);
        let flyout_bounds = sub.flyout.bounds_signal();
        let row_bounds = sub.trigger.bounds_signal();
        let viewport_bounds = sub.sentinel.bounds_signal();
        let weak = Rc::downgrade(&sub);
        Effect::new(rinch_core::leftovers::runs_again(move || {
            let b = flyout_bounds.get();
            let _ = row_bounds.get();
            let _ = viewport_bounds.get();
            let scale_gen = rinch_core::events::display_scale_changes(sub.root.doc_key());
            let Some(sub) = weak.upgrade() else {
                return;
            };
            if !sub.is_open.get() {
                return;
            }
            let waiting = sub.placement.borrow().waiting;
            if waiting {
                if (b.width <= 0.0 && b.height <= 0.0) || !measure_and_place(&sub) {
                    return;
                }
                sub.placement.borrow_mut().waiting = false;
                return;
            }
            let (m, anchor, placed_size, placed_in) = {
                let p = sub.placement.borrow();
                (p.measured, p.anchor, p.placed_size, p.window)
            };
            let placed_gen = sub.placement.borrow().scale_gen;
            // A window resize: closed (Chrome), or placed again.
            let resized = matches!(
                (placed_in, window_size(&sub)),
                (Some(was), Some(now))
                    if (was.0 - now.0).abs() > 0.5 || (was.1 - now.1).abs() > 0.5
            );
            let rescaled = placed_gen.is_some_and(|g| g != scale_gen);
            if resized || rescaled {
                if sub.opts.close_on_resize {
                    close(&sub, true);
                } else {
                    remeasure(&sub);
                }
                return;
            }
            // Its content changed size: measure it again.
            if let Some((w, h)) = placed_size
                && (b.width > 0.0 || b.height > 0.0)
                && ((b.width - w).abs() > 0.5 || (b.height - h).abs() > 0.5)
            {
                remeasure(&sub);
                return;
            }
            let (Some(m), Some(anchor), Some(now)) = (m, anchor, rect(&sub.trigger)) else {
                return;
            };
            if (now.x - anchor.x).abs() < 0.5 && (now.y - anchor.y).abs() < 0.5 {
                return;
            }
            place(&sub, m);
        }));
    }));
}
