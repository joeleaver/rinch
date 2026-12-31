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
//! The decision is [`geometry::decide`], a pure function. It is written as inline insets
//! on the dropdown element (the side's `top`/`bottom` or `left`/`right` at
//! `100%`, and the cross axis in px) with its measured width as its
//! `max-width`. An absolute box's shrink-to-fit width depends on its `left`,
//! so a dropdown sized by its content is laid out at `max-content` while
//! placed (the custom property [`place::AUTO_WIDTH`] its component rule falls
//! back to), which keeps the measured width wherever it goes. The root's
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
//! **While open** (#3662) the dropdown follows its anchor, the way Floating
//! UI's `autoUpdate` does: it is placed again, from the size it was measured
//! at, when its root moves (a page scroll, an outer menu or a card
//! moving); and it is measured again when the root or the viewport changes
//! size (a window resize, which can make it flip back, and can move a
//! caller's `max-width` in viewport units that the `max-width` written
//! hides) or the dropdown's own height changes (content that grew, shrank
//! or re-wrapped).
//! It is also measured again when its content runs further past its written
//! width (content that only wants to be wider, at the same height: `nowrap`
//! text that got longer, #3675), unless that width is a cap; and placed
//! again when its content gets narrower, which a dropdown sized by its
//! content now does with it (#3690, #3696), and when it widens back, up to
//! the width measured (#3743). These are
//! signals made in the open's own [`Scope`] — the dropdown's and the root's
//! [`NodeHandle::bounds_signal`], the dropdown's
//! [`NodeHandle::scroll_size_signal`] and the root's
//! [`NodeHandle::viewport_signal`] — disposed on close, so a closed dropdown
//! watches nothing and costs nothing. The viewport is the only boundary (not a clipping ancestor), and
//! a transformed (scaled) ancestor is not accounted for.
//!
//! **`auto_size`** ([`Collision::auto_size`], a `Popover`'s `auto_size`,
//! Floating UI's `size` middleware applied as Mantine's `middlewares.size`
//! does): the cap applies on every side, a left or right dropdown capped
//! in width to the room beside its trigger, and on the cross axis too, to
//! the viewport less the padding, scrolling (`overflow-x`/`overflow-y:
//! auto`). Off by default, as in Mantine.
//!
//! **Collision rules** (#2168). Flip and shift are each optional, and the
//! edge space is the caller's ([`Collision`]; a `Popover`'s `flip`, `shift`
//! and `collision_padding`). Both default on: Chrome's own popups (`<select>`,
//! autofill) flip to stay on screen, and Mantine's `Popover` flips and shifts
//! by default. CSS anchor positioning flips only when asked to, which is
//! what `flip: false` gives.

mod geometry;
mod place;
mod style_record;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rinch_core::dom::NodeHandle;
use rinch_core::reactive::{Effect, Scope, untracked};

pub(crate) use geometry::{Align, Collision, Side};
use place::{Ctx, Follow, Open, follow, measure_and_place, remeasure, replace};
use style_record::{Record, restore};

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
    /// Told the side a placement settles on when it is not the side the
    /// last one used (the caller's `side` before the first): a `Popover`'s
    /// `on_position_change` (#3662).
    pub on_side: Option<Rc<dyn Fn(Side)>>,
}

/// Keep `f`'s dropdown inside the viewport while `opened`.
///
/// Measured and placed on each open; while open, placed again when the root
/// moves or the viewport changes size, and measured again when the root's
/// size or the dropdown's content changes ([`place::follow`]). Call after
/// the effect that shows the dropdown, so it runs after it. Nothing is
/// watched while closed.
pub(crate) fn arm(f: Floating, opened: Rc<dyn Fn() -> bool>) {
    let f = Rc::new(f);
    let current = Rc::new(Cell::new(f.side));
    let state: Rc<RefCell<Open>> = Rc::new(RefCell::new(Open::default()));
    let written: Rc<Record> = Rc::new(RefCell::new(Vec::new()));
    let was_open = Cell::new(false);
    // What one open watches (the bounds and viewport signals and the effect
    // that follows them), disposed on close: a closed dropdown costs
    // nothing. A measurement spawned for a root not yet in the document is
    // not in it; that task runs once and does nothing once closed. An effect's run is not a scope of its
    // own (what it creates belongs to the component), so this is.
    let session: RefCell<Option<Scope>> = RefCell::new(None);
    Effect::new(rinch_core::leftovers::runs_again(move || {
        let open = opened();
        let rising = open && !was_open.get();
        was_open.set(open);
        if !open && let Some(s) = session.borrow_mut().take() {
            s.dispose();
        }
        if !rising {
            return;
        }
        let Some(dd) = find_dropdown(&f.root, f.root_class, f.dropdown_class) else {
            return;
        };
        if !f.root.layout_pending() && f.root.viewport_size().is_none() {
            // A host with no geometry (the mock document): nothing to place.
            return;
        }
        let scope = Scope::new();
        scope.run(|| open_session(&f, dd, &current, &state, &written, &opened));
        *session.borrow_mut() = Some(scope);
    }));
}

/// One open of `f`'s dropdown `dd`: measure and place it, and follow it
/// while open. Run in the open's own scope, which owns everything made here.
fn open_session(
    f: &Rc<Floating>,
    dd: NodeHandle,
    current: &Rc<Cell<Side>>,
    state: &Rc<RefCell<Open>>,
    written: &Rc<Record>,
    opened: &Rc<dyn Fn() -> bool>,
) {
    let pending = f.root.layout_pending();
    *state.borrow_mut() = Open::default();
    // Measured as the caller styled it, not as the last open left it.
    restore(&dd, written, None);
    let cx = Ctx {
        f,
        dd: &dd,
        current,
        state,
        written,
    };
    let placed = !pending && measure_and_place(&cx);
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
                let cx = Ctx {
                    f: &f,
                    dd: &dd,
                    current: &current,
                    state: &state,
                    written: &written,
                };
                let waiting = state.borrow().waiting.is_some();
                if waiting && opened() && measure_and_place(&cx) {
                    let mut s = state.borrow_mut();
                    s.waiting = None;
                    // The page's size with the tree attached and the
                    // dropdown placed, which the next publish carries: the
                    // one recorded below was asked before the mount.
                    s.viewport = f.root.viewport_size();
                }
            });
        }
    }
    // Owned by the open's scope, so freed (and unwatched) on close.
    let dd_bounds = dd.bounds_signal();
    let root_bounds = f.root.bounds_signal();
    let viewport = f.root.viewport_signal();
    // Measured in the viewport it starts at (the size it was measured in, in
    // a browser, where the measurement above settled synchronously).
    state.borrow_mut().viewport = Some(untracked(|| viewport.get()));
    // What the dropdown holds running past its written width (#3675).
    let dd_scroll = dd.scroll_size_signal();
    let (f, current, state, written) = (f.clone(), current.clone(), state.clone(), written.clone());
    Effect::new(rinch_core::leftovers::runs_again(move || {
        let d = dd_bounds.get();
        let _ = root_bounds.get();
        let vp = viewport.get();
        let _ = dd_scroll.get();
        let cx = Ctx {
            f: &f,
            dd: &dd,
            current: &current,
            state: &state,
            written: &written,
        };
        if state.borrow().waiting.is_some() {
            // Not asked whether a layout is pending: this runs as the
            // bounds are published after a layout, which is what they
            // describe, and a write some other subscriber made since
            // would leave the dropdown waiting for a change of bounds
            // that never comes.
            if (d.width <= 0.0 && d.height <= 0.0) || !measure_and_place(&cx) {
                return;
            }
            let mut s = state.borrow_mut();
            s.waiting = None;
            s.viewport = Some(vp);
            return;
        }
        match follow(&cx, d, vp) {
            Follow::Stay => {}
            Follow::Place => replace(&cx),
            Follow::Remeasure => {
                remeasure(&cx, dd_bounds);
                state.borrow_mut().viewport = Some(vp);
            }
        }
    }));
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
