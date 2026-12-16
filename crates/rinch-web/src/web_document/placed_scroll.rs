//! The web half of a placed scroll (`NodeHandle::scroll_to_fraction`,
//! [`DomScroll::request_scroll_to_fraction`](rinch_core::dom::DomScroll)).
//!
//! The target's top goes `fraction` of the way down the padding box of its
//! nearest `overflow-y: auto | scroll` ancestor (the *placed scroller*), at
//! least `margin` inside either edge, and every other scroller it is in — the
//! ones inside the placed scroller, the placed scroller's horizontal axis, and
//! every one further out, the page's included — then brings it into view the
//! `nearest` way, as desktop's `apply_scroll_into_view` does
//! (`rinch/src/app/scroll_into_view.rs`). The placed axis reads neither the
//! scroller's `scroll-padding` nor the target's `scroll-margin`, on both
//! backends; the `nearest` scrolls read both.
//!
//! The browser's `scrollIntoView` moves **every** scroller the element is in,
//! the placed one included, so one `nearest` call on the target after placing
//! it moves the placed scroller again wherever its `nearest` disagrees with the
//! placement: under `scroll-padding` or `scroll-margin` (a target 500px down
//! with `scroll-margin-top: 20px` placed at the top went to 480, and to 470
//! with `scroll-padding-top: 30px` as well), and for a target taller than the
//! scrollport placed `margin` below its top, whose start `nearest` aligns to the
//! top edge (#3631). So the work is split in two:
//!
//! 1. **Inside**: the target's `nearest` `scrollIntoView` settles the scrollers
//!    inside the placed one and the placed one's horizontal axis. The
//!    placement is then measured from where they left the target (its box
//!    clipped to their scrollports, as desktop measures it) and written, and
//!    every scroller outside the placed one is put back where it was: that
//!    call measured them against the unplaced target.
//! 2. **Outside**: what the scrollers further out bring into view is the
//!    target's border box grown by its `scroll-margin`, clipped to the
//!    scrollports it is in up to the placed one — what the browser's own walk
//!    carries outwards, and what desktop's does. That rect is handed to the
//!    browser as the placed scroller's box: a `scrollIntoView` on an element
//!    moves only the scrollers around it, and the placed scroller is given, for
//!    that one call, the inline `scroll-margin` (negative where the rect is
//!    inside its box) that makes its scroll-margin area that rect.
//!
//! Every move is instant. A scroller whose `scroll-behavior` is `smooth` is
//! then put back where it was and animated to where the two steps put it,
//! desktop's rule for a smooth scroller in a scroll into view.
//!
//! The clips count an `overflow: hidden` box as the browser does, a scroll
//! container; desktop's walk skips one (#2013). `<html>`, and a `<body>` whose
//! `overflow` goes to the viewport, are the page, never the placed scroller's
//! box. With no other scroller to place it in, the page is the placed
//! scroller: step 1 runs with every box below the page inside it (an
//! `overflow-x`-only box around the target is scrolled to it and clips it
//! before the page measures, as on desktop; #3652), and there is no step 2.
//!
//! The scrollers outside the placed one move and are put back in step 1, so
//! the browser may fire `scroll` at one whose offset ends where it began, and
//! the placed scroller (the page too) is moved by the `nearest` call before
//! its placement is written, so it may hear `scroll` for both moves; the
//! placed scroller's inline `style` is rewritten and restored around step 2
//! (an app's `MutationObserver` sees both writes).

use wasm_bindgen::JsCast;

/// A box's edges in client (viewport) px.
#[derive(Clone, Copy, Debug)]
struct Edges {
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
}

impl Edges {
    fn of(rect: &web_sys::DomRect) -> Self {
        Self {
            top: rect.top(),
            right: rect.right(),
            bottom: rect.bottom(),
            left: rect.left(),
        }
    }

    /// The overlap of `self` and `other`: an empty rect at the overlap's
    /// near corner when they do not meet (kurbo's `Rect::intersect`, desktop's
    /// clip).
    fn intersect(self, other: Self) -> Self {
        let top = self.top.max(other.top);
        let left = self.left.max(other.left);
        Self {
            top,
            left,
            bottom: self.bottom.min(other.bottom).max(top),
            right: self.right.min(other.right).max(left),
        }
    }
}

/// Place `el` in its scroll container (module docs).
pub(super) fn place(el: &web_sys::Element, fraction: f64, margin: f64) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let style = |e: &web_sys::Element, prop: &str| {
        window
            .get_computed_style(e)
            .ok()
            .flatten()
            .and_then(|cs| cs.get_property_value(prop).ok())
            .unwrap_or_default()
    };
    let scroll_container = |e: &web_sys::Element| {
        let scrolls = |axis| matches!(style(e, axis).as_str(), "auto" | "scroll" | "hidden");
        scrolls("overflow-x") || scrolls("overflow-y")
    };
    // `<html>`, and a `<body>` whose `overflow` goes to the viewport (the
    // root's is `visible`), stand for the page: their box is not the
    // scrollport, so they are never the placed scroller.
    let root = document.document_element();
    let is_page = |e: &web_sys::Element| {
        let Some(root) = &root else {
            return false;
        };
        e == root
            || (document
                .body()
                .is_some_and(|b| b.unchecked_ref::<web_sys::Element>() == e)
                && style(root, "overflow-x") == "visible"
                && style(root, "overflow-y") == "visible")
    };
    // Every ancestor, innermost first, with where it was scrolled.
    let mut chain: Vec<(web_sys::Element, (f64, f64))> = Vec::new();
    let mut cur = el.parent_element();
    while let Some(ancestor) = cur {
        cur = ancestor.parent_element();
        let at = scroll_pos(&ancestor);
        chain.push((ancestor, at));
    }
    let placed = chain
        .iter()
        .take_while(|(a, _)| !is_page(a))
        .position(|(a, _)| matches!(style(a, "overflow-y").as_str(), "auto" | "scroll"));
    // The scrollers inside the placed one: every ancestor below the page when
    // the page is the placed scroller.
    let inside = placed.unwrap_or_else(|| chain.iter().take_while(|(a, _)| !is_page(a)).count());

    // 1. Inside: the target's `nearest` call settles the scrollers inside the
    // placed one and its horizontal axis, and the placement is then measured
    // as they left the target, clipped to their scrollports, as desktop's
    // walk measures it.
    let opts = web_sys::ScrollIntoViewOptions::new();
    opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
    opts.set_inline(web_sys::ScrollLogicalPosition::Nearest);
    opts.set_behavior(web_sys::ScrollBehavior::Instant);
    el.scroll_into_view_with_scroll_into_view_options(&opts);
    let mut rect = Edges::of(&el.get_bounding_client_rect());
    for (inner, _) in chain[..inside].iter().filter(|(e, _)| scroll_container(e)) {
        rect = rect.intersect(scrollport(inner));
    }
    let Some(placed) = placed else {
        // The page is the placed scroller, its visible area the viewport's,
        // and there is nothing further out.
        if let Some(page) = document.scrolling_element() {
            let top = placement(rect, &page, 0.0, fraction, margin);
            jump(&page, None, Some(top));
        }
        glide_smooth(&chain, &style);
        return;
    };
    let scroller = chain[placed].0.clone();
    // The top of the scroller's visible area in client px: its padding box's.
    let view_top = scroller.get_bounding_client_rect().top() + f64::from(scroller.client_top());
    let top = placement(rect, &scroller, view_top, fraction, margin);
    jump(&scroller, None, Some(top));
    // That call measured the scrollers outside against the unplaced target.
    for (outer, was) in &chain[placed + 1..] {
        if scroll_pos(outer) != *was {
            jump(outer, Some(was.0), Some(was.1));
        }
    }

    // 2. Outside: the target's scroll-margin area, clipped to each scrollport
    // from its own out to the placed scroller's.
    let mut area = margin_area(el, &style);
    for (inner, _) in chain[..=placed].iter().filter(|(e, _)| scroll_container(e)) {
        area = area.intersect(scrollport(inner));
    }
    bring_outer(&scroller, area, &opts, &style);

    glide_smooth(&chain, &style);
}

/// Each scroller in `chain` (with where it was) that moved and whose
/// `scroll-behavior` is `smooth` goes back to where it was and animates to
/// where it now is.
fn glide_smooth(
    chain: &[(web_sys::Element, (f64, f64))],
    style: &dyn Fn(&web_sys::Element, &str) -> String,
) {
    for (e, was) in chain {
        let now = scroll_pos(e);
        if now != *was && style(e, "scroll-behavior") == "smooth" {
            jump(e, Some(was.0), Some(was.1));
            let to = web_sys::ScrollToOptions::new();
            to.set_left(now.0);
            to.set_top(now.1);
            to.set_behavior(web_sys::ScrollBehavior::Smooth);
            e.scroll_to_with_scroll_to_options(&to);
        }
    }
}

/// The `scrollTop` that puts the top of `rect` (the target, client px)
/// `fraction` of the way down `scroller`'s padding box (whose top is
/// `view_top` in client px), at least `margin` inside either edge (the top
/// edge wins when the target is too tall for both), clamped to what the
/// content allows and rounded to a whole px.
fn placement(
    rect: Edges,
    scroller: &web_sys::Element,
    view_top: f64,
    fraction: f64,
    margin: f64,
) -> f64 {
    let visible = f64::from(scroller.client_height());
    let at = (fraction * visible)
        .min(visible - margin - (rect.bottom - rect.top))
        .max(margin);
    let current = scroll_pos(scroller).1;
    let max = f64::from(scroller.scroll_height() - scroller.client_height()).max(0.0);
    (current + (rect.top - view_top) - at)
        .clamp(0.0, max)
        .round()
}

/// Have the scrollers around `scroller` bring `area` (client px) into view the
/// `nearest` way, by giving `scroller` for one `scrollIntoView` the inline
/// `scroll-margin` that makes its scroll-margin area `area`.
fn bring_outer(
    scroller: &web_sys::Element,
    area: Edges,
    opts: &web_sys::ScrollIntoViewOptions,
    style: &dyn Fn(&web_sys::Element, &str) -> String,
) {
    let Some(html) = scroller.dyn_ref::<web_sys::HtmlElement>() else {
        // No inline style to carry the margin (not an HTML element): its own
        // box is the nearest stand-in.
        scroller.scroll_into_view_with_scroll_into_view_options(opts);
        return;
    };
    let rect = scroller.get_bounding_client_rect();
    let border = Edges::of(&rect);
    // `scroll-margin` is in the box's own px: a scale on the chain scales it.
    let (sx, sy) = (
        local_scale(rect.width(), html.offset_width()),
        local_scale(rect.height(), html.offset_height()),
    );
    let saved = scroller.get_attribute("style");
    let inline = html.style();
    // No duration or delay, so a transition on `scroll-margin` neither holds
    // the old value for the call nor animates the restore. Only the timing
    // changes: a transition already running on the scroller (its height, a
    // border colour) keeps running, where `transition: none` would cancel it.
    let _ = inline.set_property_with_priority("transition-duration", "0s", "important");
    let _ = inline.set_property_with_priority("transition-delay", "0s", "important");
    for (side, grow) in [
        ("top", (border.top - area.top) / sy),
        ("right", (area.right - border.right) / sx),
        ("bottom", (area.bottom - border.bottom) / sy),
        ("left", (border.left - area.left) / sx),
    ] {
        let _ = inline.set_property_with_priority(
            &format!("scroll-margin-{side}"),
            &format!("{grow}px"),
            "important",
        );
    }
    scroller.scroll_into_view_with_scroll_into_view_options(opts);
    // The margin goes back while the zero timing still holds, and the style
    // is resolved before the timing comes back, so no transition starts from
    // the temporary value.
    for side in ["top", "right", "bottom", "left"] {
        let _ = inline.remove_property(&format!("scroll-margin-{side}"));
    }
    let _ = style(scroller, "scroll-margin-top");
    match saved {
        Some(s) => {
            let _ = scroller.set_attribute("style", &s);
        }
        None => {
            let _ = scroller.remove_attribute("style");
        }
    }
}

/// `el`'s border box grown by its `scroll-margin` (a length, never a
/// percentage), in client px.
fn margin_area(el: &web_sys::Element, style: &dyn Fn(&web_sys::Element, &str) -> String) -> Edges {
    let rect = el.get_bounding_client_rect();
    let mut e = Edges::of(&rect);
    let (sx, sy) = match el.dyn_ref::<web_sys::HtmlElement>() {
        // A flowed inline's offset size is its fragments' bounding box, as its
        // client rect is: no scale.
        Some(h) => (
            local_scale(rect.width(), h.offset_width()),
            local_scale(rect.height(), h.offset_height()),
        ),
        None => (1.0, 1.0),
    };
    let px = |side: &str| {
        style(el, &format!("scroll-margin-{side}"))
            .trim_end_matches("px")
            .parse::<f64>()
            .unwrap_or(0.0)
    };
    e.top -= px("top") * sy;
    e.right += px("right") * sx;
    e.bottom += px("bottom") * sy;
    e.left -= px("left") * sx;
    e
}

/// `el`'s scrollport, its padding box (`clientLeft`/`clientTop`,
/// `clientWidth`/`clientHeight`), in client px.
fn scrollport(el: &web_sys::Element) -> Edges {
    let rect = el.get_bounding_client_rect();
    let (sx, sy) = match el.dyn_ref::<web_sys::HtmlElement>() {
        Some(h) => (
            local_scale(rect.width(), h.offset_width()),
            local_scale(rect.height(), h.offset_height()),
        ),
        None => (1.0, 1.0),
    };
    let left = rect.left() + f64::from(el.client_left()) * sx;
    let top = rect.top() + f64::from(el.client_top()) * sy;
    Edges {
        top,
        left,
        right: left + f64::from(el.client_width()) * sx,
        bottom: top + f64::from(el.client_height()) * sy,
    }
}

/// How much a transform on the chain scales a box: its painted size over its
/// layout size, `1` for a box with no layout size.
fn local_scale(painted: f64, layout: i32) -> f64 {
    if layout > 0 {
        painted / f64::from(layout)
    } else {
        1.0
    }
}

/// `el`'s `(scrollLeft, scrollTop)`, fractional where the browser keeps a
/// fraction (web-sys's stable getters answer whole px).
fn scroll_pos(el: &web_sys::Element) -> (f64, f64) {
    let get = |name: &str| {
        js_sys::Reflect::get(el, &name.into())
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    };
    (get("scrollLeft"), get("scrollTop"))
}

/// Scroll `el` at once, whatever its `scroll-behavior`, on the axes given.
fn jump(el: &web_sys::Element, left: Option<f64>, top: Option<f64>) {
    let to = web_sys::ScrollToOptions::new();
    if let Some(left) = left {
        to.set_left(left);
    }
    if let Some(top) = top {
        to.set_top(top);
    }
    to.set_behavior(web_sys::ScrollBehavior::Instant);
    el.scroll_to_with_scroll_to_options(&to);
}
