//! #3652: a placed scroll (`NodeHandle::scroll_to_fraction`) through a
//! scroller inside the placed one, and with the page as the placed scroller,
//! the twin of desktop's `rinch/src/app/tests/placed_scroll_3652_tests.rs`.
//!
//! The placement is measured after the scrollers inside the placed one have
//! brought the target into view, and from the target clipped to their
//! scrollports. Such an inner scroller scrolls only sideways
//! (`overflow-x: auto; overflow-y: hidden`). The browser scrolls a hidden axis
//! in `scrollIntoView` and desktop does not (#2013), so each fixture keeps the
//! target where the browser's `nearest` leaves that axis at 0, and each test
//! states, as a positive control, what that `nearest` does to the inner
//! scroller in this engine (Chrome 159 and Firefox 160 answer the same).

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn window() -> web_sys::Window {
    web_sys::window().unwrap()
}

fn by_id(id: &str) -> web_sys::Element {
    document().get_element_by_id(id).unwrap()
}

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    target: NodeHandle,
}

impl Fixture {
    /// Mount `html`, whose target is `#p3652-t`, with the page at the top.
    fn mount(html: &'static str) -> Self {
        let host = document().create_element("div").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let out = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = out.clone();
        let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
            let root = scope.create_element("div");
            root.set_inner_html(html);
            *slot.borrow_mut() = Some(root.clone());
            root
        });
        let target = out
            .borrow_mut()
            .take()
            .unwrap()
            .query_selector("#p3652-t")
            .unwrap();
        window().scroll_to_with_x_and_y(0.0, 0.0);
        Self { root, host, target }
    }

    /// What the browser's own `nearest` `scrollIntoView` of the target does
    /// to `#p3652-x`: its `(scrollLeft, scrollTop)` afterwards. Every
    /// scroller goes back to 0, and the page to the top.
    fn nearest_moves_x(&self) -> (f64, f64) {
        let opts = web_sys::ScrollIntoViewOptions::new();
        opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
        opts.set_inline(web_sys::ScrollLogicalPosition::Nearest);
        by_id("p3652-t").scroll_into_view_with_scroll_into_view_options(&opts);
        let x = by_id("p3652-x");
        let moved = (f64::from(x.scroll_left()), f64::from(x.scroll_top()));
        for id in ["p3652-x", "p3652-s"] {
            if let Some(e) = document().get_element_by_id(id) {
                e.set_scroll_left(0 as _);
                e.set_scroll_top(0 as _);
            }
        }
        window().scroll_to_with_x_and_y(0.0, 0.0);
        moved
    }

    fn teardown(self) {
        self.root.unmount();
        self.host.remove();
        window().scroll_to_with_x_and_y(0.0, 0.0);
    }
}

/// A sideways scroller inside the placed one clips the target before it is
/// placed: the 300px-tall target in a 100px-tall `#x`, 500px down a 200x200
/// scroller, placed at the bottom (fraction 1) is measured 100px tall, so its
/// top goes 100px down (scrollTop 400), as on desktop; unclipped it would be
/// 0px down (500). `#x` brings the target, 300px along it, into its 150px
/// width: 200.
#[page_test]
fn an_inner_sideways_scroller_clips_the_placed_target() {
    let f = Fixture::mount(
        "<div id=p3652-s style=\"width:200px;height:200px;overflow:auto;scrollbar-width:none\">\
         <div style=\"height:500px\"></div>\
         <div id=p3652-x style=\"width:150px;height:100px;overflow-x:auto;\
         overflow-y:hidden;scrollbar-width:none\">\
         <div id=p3652-t style=\"width:50px;height:300px;margin-left:300px\"></div>\
         <div style=\"width:1000px;height:0\"></div></div>\
         <div style=\"height:1000px\"></div></div>",
    );
    assert_eq!(
        f.nearest_moves_x(),
        (200.0, 0.0),
        "control: the browser's `nearest` scrolls `#x` sideways only \
         (Chrome 159 and Firefox 160: 200, 0)"
    );
    f.target.scroll_to_fraction(1.0, 0.0);
    assert_eq!(
        f64::from(by_id("p3652-s").scroll_top()),
        400.0,
        "placed 100px down"
    );
    assert_eq!(
        f64::from(by_id("p3652-x").scroll_left()),
        200.0,
        "brought in"
    );
    f.teardown();
}

/// The placement is measured after the inner scroller has moved the target:
/// `#x` is turned a quarter (`translateX(100px) rotate(90deg)` about its top
/// left), so its sideways scroll moves the target down the screen. The target
/// is 600..650px along `#x` (300px long), which brings it in at 350, putting
/// it 250px down `#x`, whose top is 500px down `#s`: placed at the top,
/// scrollTop 750, as on desktop. Measured before that move, the target was
/// 1,100px down.
#[page_test]
fn the_placement_is_measured_after_the_inner_scroller_moves() {
    let f = Fixture::mount(
        "<div id=p3652-s style=\"width:200px;height:200px;overflow:auto;scrollbar-width:none\">\
         <div style=\"height:500px\"></div>\
         <div style=\"height:300px\">\
         <div id=p3652-x style=\"width:300px;height:100px;overflow-x:auto;\
         overflow-y:hidden;scrollbar-width:none;transform-origin:0 0;\
         transform:translateX(100px) rotate(90deg)\">\
         <div id=p3652-t style=\"width:50px;height:20px;margin-left:600px\"></div>\
         <div style=\"width:1000px;height:0\"></div></div></div>\
         <div style=\"height:1000px\"></div></div>",
    );
    assert_eq!(
        f.nearest_moves_x(),
        (350.0, 0.0),
        "control: the browser's `nearest` scrolls the turned `#x` along only \
         (Chrome 159 and Firefox 160: 350, 0)"
    );
    f.target.scroll_to_fraction(0.0, 0.0);
    assert_eq!(
        f64::from(by_id("p3652-x").scroll_left()),
        350.0,
        "brought in"
    );
    assert_eq!(
        f64::from(by_id("p3652-s").scroll_top()),
        750.0,
        "placed where the inner scroller left it"
    );
    f.teardown();
}

/// The page as the placed scroller: the 300px-tall target in a 100px-tall
/// sideways `#x` 3,000px down the page, placed at the window's bottom
/// (fraction 1), is measured 100px tall, so the page stops with `#x`'s top
/// 100px above the window's bottom, as on desktop. The page used to measure
/// the target unclipped (300px above the bottom, and so 200px below where it
/// now stops) and left `#x` at 0; `#x` now brings the target, 500px along it,
/// into its 200px: 350.
#[page_test]
fn the_page_measures_the_target_clipped_and_brought_in() {
    let f = Fixture::mount(
        "<div style=\"height:3000px\"></div>\
         <div id=p3652-x style=\"width:200px;height:100px;overflow-x:auto;\
         overflow-y:hidden;scrollbar-width:none\">\
         <div id=p3652-t style=\"width:50px;height:300px;margin-left:500px\"></div>\
         <div style=\"width:1000px;height:0\"></div></div>\
         <div style=\"height:3000px\"></div>",
    );
    assert_eq!(
        f.nearest_moves_x(),
        (350.0, 0.0),
        "control: the browser's `nearest` scrolls `#x` sideways only \
         (Chrome 159 and Firefox 160: 350, 0)"
    );
    let page = document().scrolling_element().unwrap();
    let view = f64::from(page.client_height());
    let x_top = by_id("p3652-x").get_bounding_client_rect().top();
    assert!(x_top > view, "control: `#x` is below the fold");
    f.target.scroll_to_fraction(1.0, 0.0);
    assert_eq!(
        f64::from(by_id("p3652-x").scroll_left()),
        350.0,
        "brought in"
    );
    let want = (x_top - (view - 100.0)).round();
    assert_eq!(
        window().scroll_y().unwrap(),
        want,
        "`#x`'s top 100px above the bottom of a {view}px window"
    );
    f.teardown();
}
