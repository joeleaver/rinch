//! #3631: a placed scroll (`NodeHandle::scroll_to_fraction`) stays where it was
//! placed under `scroll-padding` and `scroll-margin`, the twin of desktop's
//! `rinch/src/app/tests/scroll_padding_tests.rs` (`a_placed_scroll_reads_neither`)
//! and `placed_scroll_3631_tests.rs`.
//!
//! The web places the target with a `scrollTop` write and leaves the scrollers
//! further out to the browser's `nearest` `scrollIntoView`, which moves the
//! placed scroller too. It used to be called on the target, so the placed
//! scroller moved again wherever its own `nearest` disagreed with the
//! placement. Each test states, as a positive control, what that call does to
//! the placed scroller in this engine: Chrome 159 and Firefox 161 answer the
//! same here.
//!
//! The fixture: a 200x200 `overflow: auto` scroller with no bars
//! (`scrollbar-width: none`), padding or border, holding a `{before}`px block,
//! the 50px-wide target and a 1,000px block.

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

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    target: NodeHandle,
}

impl Fixture {
    /// The scroller styled `scroller`, holding a `before`px block, then the
    /// target styled `target`, then 1,000px. `page` px of page go above and
    /// below the scroller.
    fn mount(scroller: &str, before: u32, target: &str, page: u32) -> Self {
        let host = document().create_element("div").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let out = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = out.clone();
        let scroller = format!(
            "height: 200px; width: 200px; overflow: auto; scrollbar-width: none; {scroller}"
        );
        let target = format!("height: 20px; width: 50px; {target}");
        let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
            let mut block = |style: String| {
                let d = scope.create_element("div");
                d.set_attribute("style", &style);
                d
            };
            let root = block(String::new());
            let s = block(scroller.clone());
            s.set_attribute("id", "placed-3631");
            let t = block(target.clone());
            t.set_attribute("id", "placed-3631-t");
            s.append_child(&block(format!("height: {before}px")));
            s.append_child(&t);
            s.append_child(&block("height: 1000px".into()));
            root.append_child(&block(format!("height: {page}px")));
            root.append_child(&s);
            root.append_child(&block(format!("height: {page}px")));
            *slot.borrow_mut() = Some(t);
            root
        });
        let target = out.borrow_mut().take().unwrap();
        window().scroll_to_with_x_and_y(0.0, 0.0);
        Self { root, host, target }
    }

    fn scroller(&self) -> web_sys::Element {
        document().get_element_by_id("placed-3631").unwrap()
    }

    fn target(&self) -> web_sys::Element {
        document().get_element_by_id("placed-3631-t").unwrap()
    }

    /// What the browser's own `nearest` `scrollIntoView` of the target does
    /// to the scroller from `top`: the call the web used to make after
    /// placing. Leaves the scroller at 0 and the page at the top.
    fn trailing_nearest_from(&self, top: f64) -> f64 {
        let s = self.scroller();
        s.set_scroll_top(top as _);
        let opts = web_sys::ScrollIntoViewOptions::new();
        opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
        opts.set_inline(web_sys::ScrollLogicalPosition::Nearest);
        self.target()
            .scroll_into_view_with_scroll_into_view_options(&opts);
        let moved = s.scroll_top() as f64;
        s.set_scroll_top(0 as _);
        window().scroll_to_with_x_and_y(0.0, 0.0);
        moved
    }

    fn teardown(self) {
        self.root.unmount();
        self.host.remove();
        window().scroll_to_with_x_and_y(0.0, 0.0);
    }
}

/// A target 500px down placed at the top (fraction 0, margin 0) is at 500,
/// whatever its `scroll-margin` or the scroller's `scroll-padding` say, as on
/// desktop. The trailing `nearest` used to take it to 480 under
/// `scroll-margin-top: 20px` and to 470 with `scroll-padding-top: 30px` too.
#[page_test]
fn a_placed_scroll_reads_neither_scroll_margin_nor_scroll_padding() {
    for (scroller, target, trailing) in [
        ("", "scroll-margin-top: 20px", 480.0),
        ("scroll-padding-top: 30px", "", 470.0),
        ("scroll-padding-top: 30px", "scroll-margin-top: 20px", 450.0),
    ] {
        let f = Fixture::mount(scroller, 500, target, 0);
        assert_eq!(
            f.trailing_nearest_from(500.0),
            trailing,
            "control ({scroller:?}, {target:?}): the browser's `nearest` moves \
             the placed scroller (Chrome 159 and Firefox 161: {trailing})"
        );
        f.target.scroll_to_fraction(0.0, 0.0);
        assert_eq!(
            f.scroller().scroll_top() as f64,
            500.0,
            "placed at 500 ({scroller:?}, {target:?})"
        );
        f.teardown();
    }
}

/// A target taller than the scrollport, placed `margin` below its top: its
/// top stays 10px down (scrollTop 490), as on desktop. The browser's
/// `nearest` aligns the start of a box larger than the scrollport that sticks
/// out past its end, and took it to 500, with no `scroll-padding` or
/// `scroll-margin` at all.
#[page_test]
fn a_tall_target_stays_margin_below_the_top() {
    let f = Fixture::mount("", 500, "height: 300px", 0);
    assert_eq!(
        f.trailing_nearest_from(490.0),
        500.0,
        "control: the browser's `nearest` aligns the tall target's top \
         (Chrome 159 and Firefox 161: 500)"
    );
    f.target.scroll_to_fraction(0.0, 10.0);
    assert_eq!(f.scroller().scroll_top() as f64, 490.0);
    let s = f.scroller().get_bounding_client_rect().top();
    let t = f.target().get_bounding_client_rect().top();
    assert_eq!(t - s, 10.0, "the top 10px inside");
    f.teardown();
}

/// The page around a placed scroller below the fold brings in the target
/// grown by its `scroll-margin`, clipped to the placed scroller's scrollport,
/// as desktop's walk does: the target is placed at the scroller's top
/// (scrollTop 500), its `scroll-margin-top` is clipped away, and its 40px
/// `scroll-margin-bottom` is brought in, so the page stops with the scroller's
/// top 60px above the window's bottom. The trailing `nearest` used to place
/// it 20px down instead (480), and the page brought 80px in.
#[page_test]
fn the_page_brings_in_the_placed_targets_clipped_margin() {
    let f = Fixture::mount(
        "",
        500,
        "scroll-margin-top: 20px; scroll-margin-bottom: 40px",
        3000,
    );
    let viewport = window().inner_height().unwrap().as_f64().unwrap();
    assert!(
        f.scroller().get_bounding_client_rect().top() > viewport,
        "control: the scroller is below the fold"
    );
    f.target.scroll_to_fraction(0.0, 0.0);
    assert_eq!(f.scroller().scroll_top() as f64, 500.0, "placed at 500");
    let top = f.scroller().get_bounding_client_rect().top();
    assert!(
        (viewport - top - 60.0).abs() <= 1.0,
        "the scroller's top is 60px above the window's bottom \
         (got {} in a {viewport}px window)",
        viewport - top
    );
    f.teardown();
}
