//! Where a `ContextMenu`'s dropdown goes (#1761, #2170).
//!
//! The dropdown is not positioned by `top`/`left`. It sits in a *frame* that
//! covers the viewport less the collision padding (the stylesheet's
//! `.rinch-context-menu__frame`): a flex column holding `v_head`, a *line*,
//! and `v_tail`, where the line is a flex row holding `h_head`, the dropdown,
//! and `h_tail`. On each axis one spacer has the pointer's distance from that
//! edge of the frame as its size and may shrink (`flex: 0 1 auto`); the other
//! is a filler (`flex: 1 1 0px`) that takes whatever is left; the dropdown
//! neither grows nor shrinks. So:
//!
//! - When the menu fits, it hangs from the pointer (or stands on it, or ends
//!   at it horizontally) exactly as a `top`/`left` (`bottom`/`right`) anchor
//!   would put it.
//! - When it does not, the free space is negative, only the sized spacer can
//!   shrink, and it shrinks by exactly the overflow: the menu is shifted back
//!   inside the frame, ending at the padding from the edge, as Chrome and
//!   native menus shift theirs. It never goes past the frame's start: the
//!   spacer stops at 0.
//! - When it is taller than the whole frame, both vertical spacers are 0, the
//!   line overflows the frame's end, and the frame scrolls (`overflow-y:
//!   auto`); the menu starts at the padding from the top.
//!
//! **Which way it opens is decided from its measured size** (#2170), as
//! Chrome's native menu decides: below and to the right of the pointer when
//! it fits there, flipped above or to the left when it fits there instead,
//! and toward the side with more room when it fits on neither (the frame then
//! shifts it inside). Before it has been measured (the first layout of an
//! open, or a host with no geometry) it hangs from the pointer, and
//! [`arm_placement`] places it again from its size once laid out, before that
//! frame is painted (the desktop lays bounds subscribers' writes out again in
//! the same frame, `RinchApp::settle_bounds_writes`; the browser measures in
//! the same task). It replaced a flip decided from an assumed 180px width and
//! a preferred 320px of room below, which let a wider menu run off the edge
//! and flipped a short one away from room it had.
//!
//! The frame is the scroll container, not the dropdown, so a `DropdownMenu`
//! nested in the dropdown is clipped only at the viewport's edge, where it
//! would be off-screen anyway.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_core::Signal;
use rinch_core::dom::{NodeHandle, RenderScope};

/// The space kept between the menu and the viewport's edges by default; the
/// `collision_padding` prop changes it (and the stylesheet's
/// `--rinch-context-menu-collision-padding`, the frame's padding, with it).
pub const DEFAULT_COLLISION_PADDING: f32 = 4.0;

/// The four spacers' inline styles, the only placement written inline: each
/// open's numbers.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placement {
    pub v_head: String,
    pub v_tail: String,
    pub h_head: String,
    pub h_tail: String,
}

pub(crate) fn sized(axis: &str, px: f32) -> String {
    let min = if axis == "height" {
        "min-height"
    } else {
        "min-width"
    };
    format!("flex: 0 1 auto; {axis}: {}px; {min}: 0;", px.max(0.0))
}

pub(crate) fn filler(axis: &str) -> String {
    let min = if axis == "height" {
        "min-height"
    } else {
        "min-width"
    };
    format!("flex: 1 1 0px; {min}: 0;")
}

/// Where the dropdown goes for a press at `(x, y)` in a `vw` by `vh` viewport,
/// keeping `pad` from its edges, for a dropdown `size` (width, height) big;
/// `None` before it has been measured.
///
/// It hangs from the pointer when it fits below, stands on it (its bottom at
/// the pointer) when it fits above instead, and otherwise goes toward the
/// side with more room. Horizontally it starts at the pointer, or ends there
/// when it fits to the left and not to the right (or fits on neither side and
/// there is more room to the left). Then the frame keeps it inside the
/// viewport. A zero viewport (no geometry) hangs it from the pointer.
pub(crate) fn dropdown_placement(
    x: f32,
    y: f32,
    vw: f32,
    vh: f32,
    size: Option<(f32, f32)>,
    pad: f32,
) -> Placement {
    let forward = |x: f32, y: f32| Placement {
        v_head: sized("height", y - pad),
        v_tail: filler("height"),
        h_head: sized("width", x - pad),
        h_tail: filler("width"),
    };
    if vw <= 0.0 || vh <= 0.0 {
        return forward(x, y);
    }
    let x = x.clamp(0.0, vw);
    let y = y.clamp(0.0, vh);
    let Some((w, h)) = size else {
        return forward(x, y);
    };

    let fits_right = x + w + pad <= vw;
    let fits_left = x - w - pad >= 0.0;
    let end_at_pointer = !fits_right && (fits_left || x > vw - x);
    let (h_head, h_tail) = if end_at_pointer {
        (filler("width"), sized("width", vw - x - pad))
    } else {
        (sized("width", x - pad), filler("width"))
    };

    let fits_below = y + h + pad <= vh;
    let fits_above = y - h - pad >= 0.0;
    let stand_on_pointer = !fits_below && (fits_above || y > vh - y);
    let (v_head, v_tail) = if stand_on_pointer {
        (filler("height"), sized("height", vh - y - pad))
    } else {
        (sized("height", y - pad), filler("height"))
    };

    Placement {
        v_head,
        v_tail,
        h_head,
        h_tail,
    }
}

/// Where the menu was asked to open: the point and the viewport the request
/// came with (a click context's; the document's own viewport wins when it
/// has one).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct OpenPoint {
    pub x: f32,
    pub y: f32,
    pub vw: f32,
    pub vh: f32,
}

/// The nodes [`arm_placement`] writes.
pub(crate) struct Spacers {
    pub frame: NodeHandle,
    pub dropdown: NodeHandle,
    pub v_head: NodeHandle,
    pub v_tail: NodeHandle,
    pub h_head: NodeHandle,
    pub h_tail: NodeHandle,
}

/// Place the dropdown on each open, and again whenever its measured size
/// changes while open (an item a reactive block adds). Each open, and each
/// move to a new point, starts from the top of the frame, whatever an earlier
/// open of a taller menu scrolled it to.
pub(crate) fn arm_placement(
    scope: &mut RenderScope,
    nodes: Spacers,
    is_open: Rc<dyn Fn() -> bool>,
    point: Signal<OpenPoint>,
    pad: f32,
) {
    let nodes = Rc::new(nodes);
    scope.create_effect(rinch_core::leftovers::runs_again(move || {
        if !is_open() {
            return;
        }
        let p = point.get();
        let (vw, vh) = nodes
            .frame
            .viewport_size()
            .filter(|(w, h)| *w > 0.0 && *h > 0.0)
            .unwrap_or((p.vw, p.vh));
        let last: Rc<RefCell<Option<Placement>>> = Rc::new(RefCell::new(None));
        let write = {
            let nodes = nodes.clone();
            let last = last.clone();
            move |size: Option<(f32, f32)>| {
                let placement = dropdown_placement(p.x, p.y, vw, vh, size, pad);
                if last.borrow().as_ref() == Some(&placement) {
                    return;
                }
                nodes.v_head.set_attribute("style", &placement.v_head);
                nodes.v_tail.set_attribute("style", &placement.v_tail);
                nodes.h_head.set_attribute("style", &placement.h_head);
                nodes.h_tail.set_attribute("style", &placement.h_tail);
                *last.borrow_mut() = Some(placement);
            }
        };
        nodes.frame.set_scroll_top(0.0);
        write(None);
        // The browser lays out on demand: measured now. rinch-dom answers
        // from its last layout, which a pending one is about to replace.
        if !nodes.dropdown.layout_pending()
            && let Some(b) = nodes.dropdown.bounding_rect()
            && (b.width > 0.0 || b.height > 0.0)
        {
            write(Some((b.width, b.height)));
        }
        // Owned by this run, so dropped on close and on a new point.
        let bounds = nodes.dropdown.bounds_signal();
        rinch_core::reactive::Effect::new(rinch_core::leftovers::runs_again(move || {
            let b = bounds.get();
            if b.width > 0.0 || b.height > 0.0 {
                write(Some((b.width, b.height)));
            }
        }));
    }));
}

#[cfg(test)]
mod tests {
    use super::{dropdown_placement, filler, sized};

    const PAD: f32 = 4.0;

    #[test]
    fn a_menu_that_does_not_fit_below_stands_on_the_pointer() {
        // 100px above the bottom of an 800px window, a 200px menu: the tail
        // spacer holds its end at the pointer (100 - PAD below it).
        let p = dropdown_placement(50.0, 700.0, 1200.0, 800.0, Some((180.0, 200.0)), PAD);
        assert_eq!(p.v_head, filler("height"));
        assert_eq!(p.v_tail, sized("height", 96.0));
        assert_eq!(p.h_head, sized("width", 46.0));
        assert_eq!(p.h_tail, filler("width"));
    }

    #[test]
    fn a_short_menu_near_the_bottom_still_hangs_when_it_fits() {
        // The old rule flipped below 320px of room whatever the menu's size.
        let p = dropdown_placement(50.0, 700.0, 1200.0, 800.0, Some((180.0, 60.0)), PAD);
        assert_eq!(p.v_head, sized("height", 696.0));
        assert_eq!(p.v_tail, filler("height"));
    }

    #[test]
    fn a_wide_menu_flips_left_by_its_measured_width() {
        // 300px do not fit right of x = 1000 in 1200px, though the 180px the
        // old rule assumed did.
        let p = dropdown_placement(1000.0, 100.0, 1200.0, 800.0, Some((300.0, 100.0)), PAD);
        assert_eq!(p.h_head, filler("width"));
        assert_eq!(p.h_tail, sized("width", 196.0));
        // A narrow one keeps the pointer as its start.
        let p = dropdown_placement(1000.0, 100.0, 1200.0, 800.0, Some((150.0, 100.0)), PAD);
        assert_eq!(p.h_head, sized("width", 996.0));
    }

    #[test]
    fn fitting_on_neither_side_goes_toward_more_room() {
        // 300px menu in a 400px-tall window, pointer at y = 150: fits neither
        // below (246) nor above (146); there is more room below.
        let p = dropdown_placement(10.0, 150.0, 800.0, 400.0, Some((100.0, 300.0)), PAD);
        assert_eq!(p.v_head, sized("height", 146.0));
        let p = dropdown_placement(10.0, 250.0, 800.0, 400.0, Some((100.0, 300.0)), PAD);
        assert_eq!(p.v_head, filler("height"));
    }

    #[test]
    fn the_collision_padding_is_kept_from_the_edges() {
        let p = dropdown_placement(50.0, 100.0, 1200.0, 800.0, Some((100.0, 100.0)), 12.0);
        assert_eq!(p.v_head, sized("height", 88.0));
        assert_eq!(p.h_head, sized("width", 38.0));
        // 100 + 100 + 12 > 205: does not fit right with the padding.
        let p = dropdown_placement(100.0, 100.0, 205.0, 800.0, Some((100.0, 50.0)), 12.0);
        assert_eq!(
            p.h_head,
            sized("width", 88.0),
            "nor left: stays at more room"
        );
    }

    #[test]
    fn unmeasured_or_without_a_viewport_it_hangs_from_the_pointer() {
        let p = dropdown_placement(1150.0, 700.0, 1200.0, 800.0, None, PAD);
        assert_eq!(p.h_head, sized("width", 1146.0));
        assert_eq!(p.v_head, sized("height", 696.0));
        let p = dropdown_placement(10.0, 20.0, 0.0, 0.0, Some((500.0, 500.0)), PAD);
        assert_eq!(p.v_head, sized("height", 16.0));
        assert_eq!(p.h_head, sized("width", 6.0));
    }

    #[test]
    fn a_spacer_is_never_negative() {
        assert_eq!(sized("height", -3.0), sized("height", 0.0));
        assert_eq!(
            sized("width", 2.5),
            "flex: 0 1 auto; width: 2.5px; min-width: 0;"
        );
    }

    #[test]
    fn a_pointer_past_the_viewport_is_clamped_into_it() {
        let p = dropdown_placement(1300.0, 900.0, 1200.0, 800.0, Some((180.0, 100.0)), PAD);
        assert_eq!(p.h_head, filler("width"));
        assert_eq!(p.h_tail, sized("width", 0.0));
        assert_eq!(p.v_head, filler("height"));
        assert_eq!(p.v_tail, sized("height", 0.0));
    }
}
