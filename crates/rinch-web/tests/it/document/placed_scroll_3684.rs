//! #3684: a placed scroll (`NodeHandle::scroll_to_fraction`) with the page as
//! the placed scroller, when the page or a sideways scroller around the target
//! scrolls smoothly: the twin of desktop's
//! `rinch/src/app/tests/placed_scroll_3684_tests.rs`.
//!
//! The page path ends, as the general one does, by putting each moved
//! `scroll-behavior: smooth` scroller back and animating it to where the call
//! put it (`glide_smooth`, #3652). So a smooth scroller is where it was when
//! the call returns and ends where an instant one would. The fixture is
//! `placed_scroll_3652.rs`'s page test: the 300px-tall target in a
//! 100px-tall sideways `#x` 3,000px down the page, 500px along it, placed at
//! the window's bottom.

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use wasm_bindgen::JsCast;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn window() -> web_sys::Window {
    web_sys::window().unwrap()
}

fn by_id(id: &str) -> web_sys::Element {
    document().get_element_by_id(id).unwrap()
}

fn html() -> web_sys::HtmlElement {
    document()
        .document_element()
        .unwrap()
        .dyn_into::<web_sys::HtmlElement>()
        .unwrap()
}

/// Scroll the page to the top at once, whatever its `scroll-behavior`.
fn page_to_top() {
    let to = web_sys::ScrollToOptions::new();
    to.set_left(0.0);
    to.set_top(0.0);
    to.set_behavior(web_sys::ScrollBehavior::Instant);
    window().scroll_to_with_scroll_to_options(&to);
}

/// Resolve after `ms` of wall clock (animation frames run meanwhile).
async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        window()
            .set_timeout_with_callback_and_timeout_and_arguments_0(resolve.unchecked_ref(), ms)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// Wait until `read` answers `want`, or stops moving (the same answer for
/// `SETTLED` reads 50 ms apart, half a second: a glide that ends off `want`, a fractional
/// end among them, or one that never started), at most 5 s; answer what it
/// last read, for the caller's assertion to name. Waiting for `want` alone
/// spent the whole 5 s on an end a fraction off it (#3788).
async fn glide_to(read: impl Fn() -> f64, want: f64) -> f64 {
    const SETTLED: u32 = 10;
    let mut last = read();
    let mut same = 0;
    for _ in 0..100 {
        if last == want || same >= SETTLED {
            break;
        }
        sleep_ms(50).await;
        let now = read();
        same = if now == last { same + 1 } else { 0 };
        last = now;
    }
    last
}

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    target: NodeHandle,
}

impl Fixture {
    /// The page fixture, with `x_style` added to `#x`'s style, and the page
    /// at the top.
    fn mount(x_style: &str) -> Self {
        let markup = format!(
            "<div style=\"height:3000px\"></div>\
             <div id=p3684-x style=\"width:200px;height:100px;overflow-x:auto;\
             overflow-y:hidden;scrollbar-width:none;{x_style}\">\
             <div id=p3684-t style=\"width:50px;height:300px;margin-left:500px\"></div>\
             <div style=\"width:1000px;height:0\"></div></div>\
             <div style=\"height:3000px\"></div>"
        );
        let host = document().create_element("div").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let out = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = out.clone();
        let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
            let root = scope.create_element("div");
            root.set_inner_html(&markup);
            *slot.borrow_mut() = Some(root.clone());
            root
        });
        let target = out
            .borrow_mut()
            .take()
            .unwrap()
            .query_selector("#p3684-t")
            .unwrap();
        page_to_top();
        Self { root, host, target }
    }

    /// Where the page stops for the placement: `#x`'s top 100px (the
    /// target clipped to `#x`) above the window's bottom, as in #3652. Read
    /// with the page at the top, as a positive control that `#x` starts below
    /// the fold.
    fn want_page(&self) -> f64 {
        let view = f64::from(document().scrolling_element().unwrap().client_height());
        let x_top = by_id("p3684-x").get_bounding_client_rect().top();
        assert!(x_top > view, "control: `#x` is below the fold");
        (x_top - (view - 100.0)).round()
    }

    fn teardown(self) {
        let _ = html().style().remove_property("scroll-behavior");
        self.root.unmount();
        self.host.remove();
        page_to_top();
    }
}

fn page_y() -> f64 {
    window().scroll_y().unwrap()
}

fn x_left() -> f64 {
    f64::from(by_id("p3684-x").scroll_left())
}

/// A smooth page (`<html>`'s `scroll-behavior: smooth`, the viewport's) does
/// not jump: it is still at the top when the call returns and glides to where
/// an instant page stops. `#x` is not smooth, so it is brought in at once
/// (350). The page path used to write the page's offset instantly.
#[page_test]
async fn a_smooth_page_glides_to_the_placement() {
    let f = Fixture::mount("");
    let want = f.want_page();
    html()
        .style()
        .set_property("scroll-behavior", "smooth")
        .unwrap();
    f.target.scroll_to_fraction(1.0, 0.0);
    assert_eq!(page_y(), 0.0, "the page did not jump");
    assert_eq!(x_left(), 350.0, "`#x` is not smooth: brought in at once");
    assert_eq!(
        glide_to(page_y, want).await,
        want,
        "glided to the placement"
    );
    assert_eq!(x_left(), 350.0);
    f.teardown();
}

/// A smooth sideways `#x` around the target does not jump either: it is at 0
/// when the call returns and glides to 350. The page, measured with the
/// target clipped to `#x` where `#x` is headed, is placed at once.
#[page_test]
async fn a_smooth_inner_scroller_glides_on_the_page_path() {
    let f = Fixture::mount("scroll-behavior:smooth");
    let want = f.want_page();
    f.target.scroll_to_fraction(1.0, 0.0);
    assert_eq!(x_left(), 0.0, "`#x` did not jump");
    assert_eq!(page_y(), want, "the page placed the clipped target at once");
    assert_eq!(glide_to(x_left, 350.0).await, 350.0, "`#x` glided");
    assert_eq!(page_y(), want);
    f.teardown();
}
