//! #3264 in the browser: a `<textarea>`'s line bounds (`data-rinch-min-lines`
//! and `data-rinch-max-lines`, which `Textarea`'s `min_rows`/`max_rows`
//! write) are lines of its own line height inside its **own** padding and
//! border, under either `box-sizing`, and the app's `min-height`/
//! `max-height` still apply: the larger floor and the smaller cap win.
//!
//! rinch-web writes them as an inline `min-height`/`max-height` from the
//! computed style (`src/line_bounds.rs`). Before, the component wrote a
//! `calc(1.2em * N + 2 * var(--rinch-spacing-sm) + 2px)` in the default
//! padding, too tall for a restyled field, and beat the app's own floor.
//!
//! Every box here has a 20px line, 3px + 5px of padding and a 2px border, so
//! N lines are `20N + 12` tall in Chrome (by `field-sizing: content`) and in
//! Firefox (by `rows`, which each fixture sets at or above the cap) alike.
//! Each check waits two frames: rinch-web redoes the bounds in the frame
//! after a change, and the test's own frame may have been asked for first.

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::dom::line_bounds::{MAX_LINES_ATTR, MIN_LINES_ATTR};
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use wasm_bindgen::JsCast;

const HOST_MARKER: &str = "data-line-bounds-3264-host";

const CSS: &str = ".lb { display: block; margin: 0; font: 16px/20px monospace; \
        padding: 3px 0 5px; border: 2px solid black; width: 200px; \
        field-sizing: content; resize: none } \
    .lb-cb { box-sizing: content-box } \
    .lb-bb { box-sizing: border-box } \
    .lb-pad { padding: 10px 0 } \
    .lb-min150 { min-height: 150px } \
    .lb-min30 { min-height: 30px } \
    .lb-max50 { max-height: 50px } \
    .composer .rinch-textarea__input { border: none; padding: 2px 0 6px; \
        min-height: 24px; font: 14px/20px monospace; box-sizing: border-box } \
    .composer-tall .rinch-textarea__input { min-height: 50px }";

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    style: web_sys::Element,
}

impl Fixture {
    fn mount(build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) -> Self {
        let style = document().create_element("style").unwrap();
        style.set_text_content(Some(CSS));
        document().head().unwrap().append_child(&style).unwrap();
        let host = document().create_element("div").unwrap();
        host.set_attribute(HOST_MARKER, "").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), build);
        Self { root, host, style }
    }

    /// The `n`th `<textarea>` in the fixture.
    fn field(&self, n: u32) -> web_sys::HtmlElement {
        let all = self.host.query_selector_all("textarea").unwrap();
        all.item(n).unwrap().dyn_into().unwrap()
    }

    fn height(&self, n: u32) -> i32 {
        self.field(n).offset_height()
    }

    fn teardown(self) {
        self.root.unmount();
        self.host.remove();
        self.style.remove();
    }
}

async fn next_frame() {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        web_sys::window()
            .unwrap()
            .request_animation_frame(resolve.unchecked_ref())
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

async fn settle() {
    next_frame().await;
    next_frame().await;
}

/// `n` lines of `x`.
fn lines(n: usize) -> String {
    vec!["x"; n].join("\n")
}

/// A raw bounded textarea of `class` holding `value`, with `rows` set to 10.
fn bounded(
    scope: &mut RenderScope,
    class: &str,
    value: &str,
    min: Option<u32>,
    max: Option<u32>,
) -> NodeHandle {
    let ta = scope.create_element("textarea");
    ta.set_attribute("class", class);
    ta.set_attribute("rows", "10");
    ta.set_attribute("value", value);
    if let Some(n) = min {
        ta.set_attribute(MIN_LINES_ATTR, &n.to_string());
    }
    if let Some(n) = max {
        ta.set_attribute(MAX_LINES_ATTR, &n.to_string());
    }
    ta
}

/// The floor is three lines in the box's own padding and border, and the
/// cap four, under either `box-sizing`.
#[page_test]
async fn the_floor_and_the_cap_follow_the_real_box_under_both_box_sizings() {
    let f = Fixture::mount(|scope| {
        let d = scope.create_element("div");
        for sizing in ["lb-cb", "lb-bb"] {
            let class = format!("lb {sizing}");
            d.append_child(&bounded(scope, &class, "", Some(3), Some(4)));
            d.append_child(&bounded(scope, &class, &lines(10), Some(3), Some(4)));
        }
        d
    });
    settle().await;
    for (empty, full) in [(0, 1), (2, 3)] {
        assert_eq!(f.height(empty), 3 * 20 + 12, "the three-line floor");
        assert_eq!(f.height(full), 4 * 20 + 12, "the four-line cap");
        assert!(
            f.field(full).scroll_height() > f.field(full).client_height(),
            "past the cap the rest scrolls"
        );
    }
    f.teardown();
}

/// The app's `min-height` above the floor wins, under either `box-sizing`;
/// below it the floor stays. The app's `max-height` under the cap wins.
#[page_test]
async fn the_app_min_and_max_height_still_apply() {
    let f = Fixture::mount(|scope| {
        let d = scope.create_element("div");
        d.append_child(&bounded(scope, "lb lb-bb lb-min150", "", Some(3), None));
        d.append_child(&bounded(scope, "lb lb-cb lb-min150", "", Some(3), None));
        d.append_child(&bounded(scope, "lb lb-bb lb-min30", "", Some(3), None));
        d.append_child(&bounded(
            scope,
            "lb lb-bb lb-max50",
            &lines(10),
            None,
            Some(4),
        ));
        d
    });
    settle().await;
    assert_eq!(f.height(0), 150, "the app's border-box floor");
    assert_eq!(f.height(1), 150 + 12, "the app's content-box floor");
    assert_eq!(f.height(2), 3 * 20 + 12, "the three-line floor over 30px");
    assert_eq!(f.height(3), 50, "the app's cap under four lines");
    f.teardown();
}

/// A restyle after mount is followed: more padding under `border-box`
/// raises the floor's border box, and removing the bounds lets go.
#[page_test]
async fn a_restyle_or_a_bound_removal_is_followed() {
    let f = Fixture::mount(|scope| bounded(scope, "lb lb-bb", "", Some(3), None));
    settle().await;
    assert_eq!(f.height(0), 3 * 20 + 12);
    f.field(0).set_class_name("lb lb-bb lb-pad");
    settle().await;
    assert_eq!(f.height(0), 3 * 20 + 24, "10px of padding above and below");
    f.teardown();

    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let out = slot.clone();
    let f = Fixture::mount(move |scope| {
        let ta = bounded(scope, "lb lb-bb", "", Some(3), Some(5));
        *out.borrow_mut() = Some(ta.clone());
        ta
    });
    settle().await;
    let inline = |p: &str| f.field(0).style().get_property_value(p).unwrap();
    assert!(!inline("min-height").is_empty(), "precondition: a floor");
    assert!(!inline("max-height").is_empty(), "precondition: a cap");
    let ta = slot.borrow_mut().take().unwrap();
    ta.remove_attribute(MIN_LINES_ATTR);
    settle().await;
    assert_eq!(inline("min-height"), "", "the floor is let go");
    assert!(!inline("max-height").is_empty(), "the cap stays");
    ta.remove_attribute(MAX_LINES_ATTR);
    settle().await;
    assert_eq!(inline("max-height"), "", "the cap is let go");
    f.teardown();
}

/// The issue's composer through the component: one line in its own 8px of
/// padding, capped at three lines; the app's taller `min-height` wins.
#[page_test]
async fn the_restyled_composer_component() {
    let value = Signal::new(String::new());
    let f = Fixture::mount(move |scope| {
        let d = scope.create_element("div");
        for class in ["composer", "composer composer-tall"] {
            let wrap = scope.create_element("div");
            wrap.set_attribute("class", class);
            let field = Textarea {
                autosize: true,
                min_rows: Some(1),
                max_rows: Some(3),
                value_fn: Some(std::rc::Rc::new(move || value.get())),
                ..Default::default()
            };
            wrap.append_child(&field.render(scope, &[]));
            d.append_child(&wrap);
        }
        d
    });
    settle().await;
    assert_eq!(f.height(0), 20 + 8, "one line and 8px of padding");
    assert_eq!(f.height(1), 50, "the app's 50px floor");
    value.set(lines(5));
    settle().await;
    assert_eq!(f.height(0), 3 * 20 + 8, "five lines capped at three");
    assert_eq!(f.height(1), 3 * 20 + 8, "over the app's floor");
    f.teardown();
}
