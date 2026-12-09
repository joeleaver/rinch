//! #3212: `NodeHandle`'s `client_*` and `scroll_*` in the browser, the twin of
//! `rinch-dom/tests/it/scroll_and_transforms/client_box_3212_tests.rs`. The
//! fixture is the same: a 300x200 border box with padding 7 / 11 / 13 / 17
//! and borders 2 / 3 / 5 / 4 (top / right / bottom / left), so a getter that
//! leaves a side out, counts one twice or takes the wrong one fails.
//!
//! The browser's answer is the padding box less a scrollbar that takes room.
//! The engines' bars do take room here (a classic bar, whatever its
//! thickness), unlike desktop's overlays; the thickness is measured from a
//! reference `overflow: scroll` box, not assumed. The overflow is measured
//! from the padding box's edge: 7 + 500 + 13 down, 17 + 600 + 11 across.
//! The scroller is `position: relative`, the containing block of an
//! absolute child.
//!
//! **The engines differ** on a box that does not scroll (`visible`, `clip`):
//! Chrome 158 extends only a scroll container's in-flow content by the end
//! padding (617x507 here, css-overflow-3 §2.2), Firefox 160 extends every
//! box's (628x520). Desktop answers Chrome's. Firefox also answers a
//! non-zero `scrollWidth`/`scrollHeight` for an inline box (3x43 here) where
//! Chrome answers 0. Each such test states both engines' measured answers.

use crate::engine;
use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use wasm_bindgen::JsCast;

const HOST_MARKER: &str = "data-client-box-3212-host";

const CSS: &str = ":where([data-client-box-3212-host]) div { margin: 0; padding: 0; border: 0 } \
    .cb-s { box-sizing: border-box; width: 300px; height: 200px; \
            padding: 7px 11px 13px 17px; border-style: solid; border-color: black; \
            border-width: 2px 3px 5px 4px; position: relative } \
    .cb-auto { overflow: auto } \
    .cb-visible { overflow: visible } \
    .cb-hidden { overflow: hidden } \
    .cb-clip { overflow: clip } \
    .cb-rtl { direction: rtl } \
    .cb-none { display: none } \
    .cb-contents { display: contents } \
    .cb-inline { display: inline } \
    .cb-big { width: 600px; height: 500px } \
    .cb-small { width: 10px; height: 10px } \
    .cb-mid { width: 265px; height: 10px } \
    .cb-ib { display: inline-block } \
    .cb-abs { position: absolute; top: 0; left: 0 } \
    .cb-abs-right { position: absolute; top: 0; right: 0 } \
    .cb-moved { transform: translateX(50px) } \
    .cb-rel { position: relative; left: 30px; top: 20px } \
    .cb-ref { width: 100px; height: 100px; overflow: scroll }";

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    style: web_sys::Element,
    scroller: NodeHandle,
}

impl Fixture {
    /// The scroller, of class `cb-s` and `overflow`, holding one `child`.
    fn mount(overflow: &'static str, child: &'static str) -> Self {
        Self::mount_nested(overflow, child, None)
    }

    /// [`Self::mount`] whose child holds one `grandchild`.
    fn mount_nested(
        overflow: &'static str,
        child: &'static str,
        grandchild: Option<&'static str>,
    ) -> Self {
        let style = document().create_element("style").unwrap();
        style.set_text_content(Some(CSS));
        document().head().unwrap().append_child(&style).unwrap();
        let host = document().create_element("div").unwrap();
        host.set_attribute(HOST_MARKER, "").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let out = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = out.clone();
        let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
            let s = scope.create_element("div");
            s.set_attribute("class", &format!("cb-s {overflow}"));
            let c = scope.create_element("div");
            c.set_attribute("class", child);
            if let Some(grandchild) = grandchild {
                let g = scope.create_element("div");
                g.set_attribute("class", grandchild);
                c.append_child(&g);
            }
            s.append_child(&c);
            *slot.borrow_mut() = Some(s.clone());
            s
        });
        let scroller = out.borrow_mut().take().unwrap();
        Self {
            root,
            host,
            style,
            scroller,
        }
    }

    /// The scroller's own element, to compare with what the browser answers.
    fn element(&self) -> web_sys::Element {
        self.host.query_selector(".cb-s").unwrap().unwrap()
    }

    fn teardown(self) {
        self.root.unmount();
        self.host.remove();
        self.style.remove();
    }
}

/// The scrollable overflow of a box that does not scroll, holding in-flow
/// content: Chrome's `(width, height)` with the start padding alone, or
/// Firefox's with the end padding too (see the module doc).
fn unscrolled(chrome: (f64, f64), gecko: (f64, f64)) -> (f64, f64) {
    if engine::is_gecko() { gecko } else { chrome }
}

/// The thickness of a classic scrollbar: the width an `overflow: scroll`
/// box's bar takes from its client box (0 where the engine overlays its bars).
fn scrollbar_thickness() -> f64 {
    let r: web_sys::HtmlElement = document()
        .create_element("div")
        .unwrap()
        .dyn_into()
        .unwrap();
    r.set_class_name("cb-ref");
    document().body().unwrap().append_child(&r).unwrap();
    let thickness = (r.offset_width() - r.client_width()) as f64;
    r.remove();
    thickness
}

/// Both bars up: the padding box (293x193) less the bars, the top and left
/// border widths, and the overflow from the padding edge.
#[page_test]
fn an_overflowing_scroller_answers_the_padding_box() {
    let f = Fixture::mount("cb-auto", "cb-big");
    let sb = scrollbar_thickness();
    let s = &f.scroller;
    assert_eq!(s.client_width(), 293.0 - sb);
    assert_eq!(s.client_height(), 193.0 - sb);
    assert_eq!(s.client_top(), 2.0);
    assert_eq!(s.client_left(), 4.0);
    assert_eq!(s.scroll_width(), 628.0);
    assert_eq!(s.scroll_height(), 520.0);
    // The handle answers what the element itself answers.
    let el = f.element();
    assert_eq!(s.client_width(), el.client_width() as f64);
    assert_eq!(s.client_height(), el.client_height() as f64);
    assert_eq!(s.client_top(), el.client_top() as f64);
    assert_eq!(s.client_left(), el.client_left() as f64);
    assert_eq!(s.scroll_width(), el.scroll_width() as f64);
    assert_eq!(s.scroll_height(), el.scroll_height() as f64);
    f.teardown();
}

/// A scroller holding less than its box: no bars, and the overflow is the
/// client box, never less.
#[page_test]
fn a_scroller_holding_less_answers_its_client_size() {
    let f = Fixture::mount("cb-auto", "cb-small");
    let s = &f.scroller;
    assert_eq!(s.client_width(), 293.0);
    assert_eq!(s.client_height(), 193.0);
    assert_eq!(s.scroll_width(), 293.0);
    assert_eq!(s.scroll_height(), 193.0);
    f.teardown();
}

/// A box that does not scroll answers its padding box too, and its overflow
/// gains only the start padding: 17 + 600 by 7 + 500. The end padding is a
/// scroll container's alone (css-overflow-3).
#[page_test]
fn a_box_that_does_not_scroll_answers_the_padding_box() {
    let f = Fixture::mount("cb-visible", "cb-big");
    let s = &f.scroller;
    assert_eq!(s.client_width(), 293.0);
    assert_eq!(s.client_height(), 193.0);
    assert_eq!(s.client_top(), 2.0);
    assert_eq!(s.client_left(), 4.0);
    assert_eq!(
        (s.scroll_width(), s.scroll_height()),
        unscrolled((617.0, 507.0), (628.0, 520.0))
    );
    f.teardown();
}

/// `overflow: hidden` is a scroll container: the end padding counts. It
/// draws no bar, so the client box is the whole padding box.
#[page_test]
fn a_hidden_box_keeps_the_end_padding() {
    let f = Fixture::mount("cb-hidden", "cb-big");
    let s = &f.scroller;
    assert_eq!(s.client_width(), 293.0);
    assert_eq!(s.scroll_width(), 628.0);
    assert_eq!(s.scroll_height(), 520.0);
    f.teardown();
}

/// In `direction: rtl` the inline-start padding is the right one: 11 + 600.
#[page_test]
fn a_right_to_left_box_that_does_not_scroll_gains_its_right_padding() {
    let f = Fixture::mount("cb-visible cb-rtl", "cb-big");
    let s = &f.scroller;
    assert_eq!(
        (s.scroll_width(), s.scroll_height()),
        unscrolled((611.0, 507.0), (628.0, 520.0))
    );
    f.teardown();
}

/// `(scroll_width, scroll_height)` of the scroller of class `overflow`
/// holding `child` (holding `grandchild`), checked against what the element
/// itself answers.
fn scroll_size(
    overflow: &'static str,
    child: &'static str,
    grandchild: Option<&'static str>,
) -> (f64, f64) {
    let f = Fixture::mount_nested(overflow, child, grandchild);
    let s = &f.scroller;
    let got = (s.scroll_width(), s.scroll_height());
    let el = f.element();
    assert_eq!(
        got,
        (el.scroll_width() as f64, el.scroll_height() as f64),
        "{overflow} / {child}: the handle and the element"
    );
    f.teardown();
    got
}

/// A box measured where it is drawn counts its border box from the padding
/// box's edge, never extended by padding: an absolute child at `left: 0;
/// top: 0` answers 600x500 at every `overflow`.
#[page_test]
fn an_absolute_child_counts_its_border_box_alone() {
    let got = ["cb-visible", "cb-hidden", "cb-auto"].map(|o| scroll_size(o, "cb-big cb-abs", None));
    assert_eq!(got, [(600.0, 500.0); 3], "visible, hidden, auto");
}

/// In rtl an absolute child against the right edge: 600x500.
#[page_test]
fn a_right_to_left_absolute_child_counts_its_border_box_alone() {
    assert_eq!(
        scroll_size("cb-visible cb-rtl", "cb-big cb-abs-right", None),
        (600.0, 500.0)
    );
}

/// A transformed child counts where it is drawn (17 + 50 + 600 across), and
/// its untransformed box in flow, extended by the end padding in a scroll
/// container (7 + 500 + 13 down).
#[page_test]
fn a_transformed_child_counts_where_it_is_drawn() {
    let got = ["cb-visible", "cb-auto"].map(|o| scroll_size(o, "cb-big cb-moved", None));
    let visible = unscrolled((667.0, 507.0), (667.0, 520.0));
    assert_eq!(got, [visible, (667.0, 520.0)], "visible, auto");
}

/// A `relative` child counts at its offset: 17 + 30 + 600 by 7 + 20 + 500.
#[page_test]
fn a_relative_child_counts_at_its_offset() {
    let got = ["cb-visible", "cb-auto"].map(|o| scroll_size(o, "cb-big cb-rel", None));
    assert_eq!(got, [(647.0, 527.0); 2], "visible, auto");
}

/// A grandchild overflowing its 265x10 parent counts its border box, with
/// no end padding, whether the box scrolls or not.
#[page_test]
fn a_grandchilds_overflow_gains_no_end_padding() {
    let got =
        ["cb-visible", "cb-hidden", "cb-auto"].map(|o| scroll_size(o, "cb-mid", Some("cb-big")));
    assert_eq!(got, [(617.0, 507.0); 3], "visible, hidden, auto");
}

/// In rtl, `overflow: hidden`: a grandchild reaches 11 + 600 from the right,
/// with no end padding; an in-flow child keeps both paddings.
#[page_test]
fn a_right_to_left_hidden_box_measures_a_grandchild_without_end_padding() {
    assert_eq!(
        scroll_size("cb-hidden cb-rtl", "cb-mid", Some("cb-big")),
        (611.0, 507.0)
    );
    assert_eq!(
        scroll_size("cb-hidden cb-rtl", "cb-big", None),
        (628.0, 520.0)
    );
}

/// `overflow: clip` clips without being a scroll container: start padding
/// only.
#[page_test]
fn a_clip_box_gains_only_the_start_padding() {
    assert_eq!(
        scroll_size("cb-clip", "cb-big", None),
        unscrolled((617.0, 507.0), (628.0, 520.0))
    );
}

/// An `inline-block` box that does not scroll measures as a block does.
#[page_test]
fn an_inline_block_box_gains_only_the_start_padding() {
    assert_eq!(
        scroll_size("cb-visible cb-ib", "cb-big", None),
        unscrolled((617.0, 507.0), (628.0, 520.0))
    );
}

/// A node with no CSS box answers 0 from every getter: its padding and
/// border do not leak through.
#[page_test]
fn a_node_with_no_box_answers_zero() {
    for class in ["cb-auto cb-none", "cb-auto cb-contents", "cb-inline"] {
        let f = Fixture::mount(class, "cb-big");
        let s = &f.scroller;
        let all = [
            s.client_width(),
            s.client_height(),
            s.client_top(),
            s.client_left(),
            s.scroll_width(),
            s.scroll_height(),
        ];
        // Firefox measures an inline box's overflow all the same; the handle
        // answers what the element does.
        let el = f.element();
        let scroll = if class == "cb-inline" && engine::is_gecko() {
            [el.scroll_width() as f64, el.scroll_height() as f64]
        } else {
            [0.0; 2]
        };
        assert_eq!(all, [0.0, 0.0, 0.0, 0.0, scroll[0], scroll[1]], "{class}");
        f.teardown();
    }
}
