//! Keeping an anchored dropdown inside the viewport (issue #1764).
//!
//! `DropdownMenu` and `Popover` hang their dropdown off their own root with
//! `position: absolute`, so it follows the trigger when the page scrolls and
//! keeps its place in the DOM (nested menus, CSS hooks). What that does not do
//! is keep it on screen: a trigger near the window's bottom or right edge sent
//! the dropdown past it. On each open this module measures and corrects it, the
//! way Floating UI's `flip`, `shift` and `size` middlewares do:
//!
//! - **flip**: the dropdown opens on its preferred side when it fits there
//!   (inside the viewport), else on the opposite side when it fits there;
//! - **size**: one that fits on neither side goes on the side with more room,
//!   capped to that room and scrolling (`max-height` + `overflow-y: auto`; top
//!   and bottom sides only);
//! - **shift**: on the cross axis one that runs past the viewport's edge is
//!   moved back inside it, keeping [`Collision::padding`] (8px by default) from the
//!   edge (to the start edge when it is wider than the viewport). One that fits is not moved, so a
//!   menu under a trigger flush with the window's edge stays flush.
//!
//! The decision is [`decide`], a pure function. It is written as inline insets
//! on the dropdown element (the side's `top`/`bottom` or `left`/`right` at
//! `100%`, and the cross axis in px) with its measured width pinned, since an
//! absolute box's shrink-to-fit width depends on its `left`. The root's
//! position class is swapped to the side used, as `DropdownMenu`'s old flip
//! did, so a `Popover`'s arrow points the right way. Never a `transform` on a
//! `DropdownMenu` panel or a `Popover` dropdown — a centred one is centred
//! here, from its measured size, not by `translate(-50%)` (#1372): a transform
//! makes the panel the containing block of a nested menu's `position: fixed`
//! backdrop, in a browser and in rinch.
//!
//! **When it is measured.** The browser lays out on demand, so on the web
//! the dropdown is measured and placed in the same task as the open. rinch-dom
//! answers geometry from its last layout, and right after the open's own class
//! write a layout is pending ([`NodeHandle::layout_pending`]): the dropdown is
//! then measured from a [`NodeHandle::bounds_signal`] that wakes after that
//! layout, and the runtime lays the placement out again before the frame is
//! painted (`RinchApp::settle_bounds_writes`). Either way no painted frame
//! shows the dropdown where it does not belong.
//!
//! While open, the dropdown is placed again whenever its root moves (a page
//! scroll, an outer menu placing itself), from the size measured at open —
//! or, for a left or right one that is not start-aligned, whenever its height
//! changes, from the new height (#1372: it is centred here, not by a
//! `translate`); a
//! window resize that does not move the root keeps the placement until the
//! next open, and so does any other change of the dropdown's own content (its
//! width is pinned). The viewport is the only boundary (not a clipping ancestor), and a
//! transformed (scaled) ancestor is not accounted for.
//!
//! **Collision rules** (#2168). Flip and shift are each optional, and the
//! edge space is the caller's ([`Collision`]; a `Popover`'s `flip`, `shift`
//! and `collision_padding`). Both default on: Chrome's own popups (`<select>`,
//! autofill) flip to stay on screen, and Mantine's `Popover` flips and shifts
//! by default. CSS anchor positioning flips only when asked to, which is
//! what `flip: false` gives.

mod geometry;
mod style_record;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rinch_core::dom::NodeHandle;
use rinch_core::reactive::Effect;

pub(crate) use geometry::{Align, Collision, Rect, Side, decide};
use style_record::{Record, px, restore, write};

/// One component's dropdown, as [`arm`] places it.
pub(crate) struct Floating {
    /// The component's root: what the dropdown's insets are relative to, and
    /// what carries the position class.
    pub root: NodeHandle,
    /// The class every root of this component carries (`rinch-popover`): the
    /// dropdown search does not enter a nested one.
    pub root_class: &'static str,
    /// The dropdown's class (`rinch-popover__dropdown`).
    pub dropdown_class: &'static str,
    /// The side and alignment the caller asked for.
    pub side: Side,
    pub align: Align,
    /// The gap between anchor and dropdown, in px.
    pub offset: f32,
    /// Which corrections are made, and the edge space they keep.
    pub collision: Collision,
    /// The root's position class for the dropdown on a side: the caller's
    /// own class for `side`, its flipped twin for the opposite side.
    pub class_for: Rc<dyn Fn(Side) -> &'static str>,
}

/// What one open of a dropdown knows.
#[derive(Default)]
struct Open {
    /// The dropdown, waiting for a layout to be measured in.
    waiting: Option<NodeHandle>,
    /// Its own size, measured once per open before anything was written.
    size: Option<(f32, f32)>,
    /// The anchor it was last placed against.
    anchor: Option<Rect>,
}

/// Keep `f`'s dropdown inside the viewport while `opened`.
///
/// Measured and placed on each open; placed again while open whenever the
/// root moves (a page scroll, a menu around it placing itself), from the size
/// measured at open. Call after the effect that shows the dropdown, so it
/// runs after it.
pub(crate) fn arm(f: Floating, opened: Rc<dyn Fn() -> bool>) {
    let f = Rc::new(f);
    let current = Rc::new(Cell::new(f.side));
    let state: Rc<RefCell<Open>> = Rc::new(RefCell::new(Open::default()));
    let written: Rc<Record> = Rc::new(RefCell::new(Vec::new()));
    let was_open = Cell::new(false);
    Effect::new(move || {
        let open = opened();
        let rising = open && !was_open.get();
        was_open.set(open);
        if !rising {
            return;
        }
        let Some(dd) = find_dropdown(&f.root, f.root_class, f.dropdown_class) else {
            return;
        };
        let pending = f.root.layout_pending();
        if !pending && f.root.viewport_size().is_none() {
            // A host with no geometry (the mock document): nothing to place.
            return;
        }
        *state.borrow_mut() = Open::default();
        // Measured as the caller styled it, not as the last open left it.
        restore(&dd, &written, None);
        let placed = !pending && measure_and_place(&f, &dd, &current, &state, &written);
        if !placed {
            // Measured after the next layout, which lays out the placement
            // again before that frame is painted (desktop:
            // `RinchApp::settle_bounds_writes`; the browser lays out again
            // after a `ResizeObserver` callback writes).
            state.borrow_mut().waiting = Some(dd.clone());
            if !pending {
                // No layout is pending and still nothing to measure: the root
                // is not in the document yet — a dropdown open at mount, in
                // the browser, which attaches the tree after the render. Try
                // again once the mount's task is done (a microtask there;
                // the next turn of the loop on desktop), before the first
                // frame is painted: the bounds refresh below comes a frame
                // later (#1372 — the centred `Popover` dropdown has no
                // `translate(-50%)` to fall back on until it is placed).
                let (f, dd, current, state, written, opened) = (
                    f.clone(),
                    dd.clone(),
                    current.clone(),
                    state.clone(),
                    written.clone(),
                    opened.clone(),
                );
                rinch_core::spawn_local(async move {
                    let waiting = state.borrow().waiting.is_some();
                    if waiting && opened() && measure_and_place(&f, &dd, &current, &state, &written)
                    {
                        state.borrow_mut().waiting = None;
                    }
                });
            }
        }
        // Both owned by this run of the effect, so freed (and unwatched) on
        // close.
        let dd_bounds = dd.bounds_signal();
        let root_bounds = f.root.bounds_signal();
        let f = f.clone();
        let current = current.clone();
        let state = state.clone();
        let written = written.clone();
        Effect::new(move || {
            let d = dd_bounds.get();
            let _ = root_bounds.get();
            let waiting = state.borrow().waiting.clone();
            if let Some(dd) = waiting {
                // Not asked whether a layout is pending: this runs as the
                // bounds are published after a layout, which is what they
                // describe, and a write some other subscriber made since
                // would leave the dropdown waiting for a change of bounds
                // that never comes.
                if (d.width <= 0.0 && d.height <= 0.0)
                    || !measure_and_place(&f, &dd, &current, &state, &written)
                {
                    return;
                }
                state.borrow_mut().waiting = None;
                return;
            }
            // Placed: follow the root when it moves, and the dropdown's own
            // height when it is aligned by it.
            let (size, anchor) = {
                let s = state.borrow();
                (s.size, s.anchor)
            };
            let (Some(mut size), Some(anchor)) = (size, anchor) else {
                return;
            };
            let Some(now) = root_rect(&f.root) else {
                return;
            };
            // A left or right dropdown centred (or end-aligned) on its anchor
            // is placed from its height, which its content can change while
            // it is open: it is placed again from the new one, as the
            // `translateY(-50%)` it replaced (#1372) re-centred it. Its width
            // is pinned by the placement, and a top or bottom one's height is
            // capped, not aligned.
            let resized = !current.get().vertical()
                && f.align != Align::Start
                && d.height > 0.0
                && (d.height - size.1).abs() >= 0.5;
            if resized {
                size.1 = d.height;
                state.borrow_mut().size = Some(size);
            }
            if !resized
                && (now.x - anchor.x).abs() < 0.5
                && (now.y - anchor.y).abs() < 0.5
                && (now.w - anchor.w).abs() < 0.5
                && (now.h - anchor.h).abs() < 0.5
            {
                return;
            }
            place(&f, &dd, &current, &state, &written, size, now);
        });
    });
}

fn root_rect(root: &NodeHandle) -> Option<Rect> {
    let a = root.bounding_rect()?;
    Some(Rect {
        x: a.x,
        y: a.y,
        w: a.width,
        h: a.height,
    })
}

/// Measure `dd` (with nothing of a placement on it) and place it; `false`
/// when there is nothing to measure yet.
fn measure_and_place(
    f: &Floating,
    dd: &NodeHandle,
    current: &Cell<Side>,
    state: &RefCell<Open>,
    written: &Record,
) -> bool {
    let Some(anchor) = root_rect(&f.root) else {
        return false;
    };
    let Some(d) = dd.bounding_rect() else {
        return false;
    };
    if d.width <= 0.0 && d.height <= 0.0 {
        return false;
    }
    state.borrow_mut().size = Some((d.width, d.height));
    place(f, dd, current, state, written, (d.width, d.height), anchor)
}

/// Place a `size` dropdown against `anchor`.
fn place(
    f: &Floating,
    dd: &NodeHandle,
    current: &Cell<Side>,
    state: &RefCell<Open>,
    written: &Record,
    size: (f32, f32),
    anchor: Rect,
) -> bool {
    let Some(viewport) = f.root.viewport_size() else {
        return false;
    };
    state.borrow_mut().anchor = Some(anchor);
    let dec = decide(
        anchor,
        size,
        viewport,
        f.side,
        f.align,
        f.offset,
        f.collision,
    );
    let was = current.get();
    if dec.side != was {
        f.root.remove_class((f.class_for)(was));
        f.root.add_class((f.class_for)(dec.side));
        current.set(dec.side);
    }
    let w = size.0;
    let width = px(w);
    if dec.side.vertical() {
        // The start edge, centred or not: no dropdown is centred by a
        // `translate` (#1372, `styles/popover.rs`).
        let left = px(dec.cross - anchor.x);
        let (top, bottom) = if dec.side == Side::Bottom {
            ("100%", "auto")
        } else {
            ("auto", "100%")
        };
        write(
            dd,
            written,
            &[
                ("top", top),
                ("bottom", bottom),
                ("left", &left),
                ("right", "auto"),
                ("width", &width),
                ("box-sizing", "border-box"),
            ],
        );
    } else {
        let top = px(dec.cross - anchor.y);
        let (left, right) = if dec.side == Side::Right {
            ("100%", "auto")
        } else {
            ("auto", "100%")
        };
        write(
            dd,
            written,
            &[
                ("left", left),
                ("right", right),
                ("top", &top),
                ("bottom", "auto"),
                ("width", &width),
                ("box-sizing", "border-box"),
            ],
        );
    }
    // The size was measured under the caller's own `max-height`, so a cap
    // is only written below it: min(the caller's, the room).
    match dec.cap {
        Some(cap) => write(
            dd,
            written,
            &[("max-height", &px(cap)), ("overflow-y", "auto")],
        ),
        None => restore(dd, written, Some(&["max-height", "overflow-y"])),
    }
    true
}

fn has_class(node: &NodeHandle, class: &str) -> bool {
    node.get_attribute("class")
        .is_some_and(|c| c.split_whitespace().any(|t| t == class))
}

/// The first `dropdown_class` element under `root`, not entering a nested
/// `root_class` (another menu's own dropdown).
pub(crate) fn find_dropdown(
    root: &NodeHandle,
    root_class: &str,
    dropdown_class: &str,
) -> Option<NodeHandle> {
    for child in root.children() {
        if has_class(&child, dropdown_class) {
            return Some(child);
        }
        if has_class(&child, root_class) {
            continue;
        }
        if let Some(found) = find_dropdown(&child, root_class, dropdown_class) {
            return Some(found);
        }
    }
    None
}
