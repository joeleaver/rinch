//! Issues #3690 and #3696 in a real browser. An open `Popover` whose
//! dropdown is sized by its content narrows with it and is placed again, as
//! Floating UI's unpinned element does; and a wake after the open re-places
//! a dropdown whose content runs past its width by a fraction of a pixel
//! without measuring it again (whole-pixel `scrollWidth`/`clientWidth` do
//! not move with its position). The desktop twins are in
//! `rinch/src/app/tests/popover_replace_3662_tests.rs`.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- components::popover_follow_3690::
//! ```

use super::popover_follow_3675::{bdoc, frames, mount, one};
use crate::page_frame::page_test;
use rinch::components::{Popover, PopoverDropdown, PopoverTarget};
use rinch_core::{Component, Signal};
use wasm_bindgen::JsCast;

/// A `trigger_w`x20 trigger in a fixed card at (`left`, 40), its centred
/// popover's dropdown holding one `#body-3690` element, whose style `body`
/// writes; open.
fn build(trigger_w: f64, left: Signal<f64>, body: Signal<String>) {
    mount(move |scope| {
        let trigger = scope.create_element("div");
        trigger.set_attribute("style", &format!("width: {trigger_w}px; height: 20px;"));
        let b = scope.create_element("div");
        b.set_attribute("id", "body-3690");
        b.set_text("word word word word word word");
        let bb = b.clone();
        rinch_core::reactive::Effect::new(move || bb.set_attribute("style", &body.get()));
        let t = PopoverTarget.render(scope, &[trigger]);
        let d = PopoverDropdown.render(scope, &[b]);
        let comp = Popover {
            opened: true,
            position: "bottom".into(),
            ..Default::default()
        }
        .render(scope, &[t, d]);
        comp.set_attribute("data-probe", "root");
        let card = scope.create_element("div");
        let c = card.clone();
        rinch_core::reactive::Effect::new(move || {
            c.set_attribute(
                "style",
                &format!(
                    "position: fixed; left: {}px; top: 40px; line-height: 0;",
                    left.get()
                ),
            );
        });
        card.append_child(&comp);
        card
    });
}

fn dropdown() -> web_sys::HtmlElement {
    one("[data-probe=root] .rinch-popover__dropdown")
}

fn centre_gap() -> f64 {
    let p = dropdown().get_bounding_client_rect();
    let t = one("[data-probe=root] .rinch-popover__target").get_bounding_client_rect();
    (p.left() + p.width() / 2.0) - (t.left() + t.width() / 2.0)
}

/// **Fails before #3690/#3696:** content that got narrower, at the same
/// height, kept the width pinned at open. It narrows with its content and is
/// centred on the trigger again.
#[page_test]
async fn content_that_narrows_while_open_is_placed_again() {
    let body = Signal::new("width: 300px; height: 40px;".to_string());
    build(40.0, Signal::new(200.0), body);
    frames(2).await;
    let w0 = dropdown().get_bounding_client_rect().width();
    assert!(w0 > 300.0, "premise: opens wider than 300px ({w0})");
    assert!(centre_gap().abs() < 0.6, "premise: centred");
    body.set("width: 200px; height: 40px;".to_string());
    frames(4).await;
    let w = dropdown().get_bounding_client_rect().width();
    assert!(
        (w0 - w - 100.0).abs() < 0.6,
        "narrowed with its content: {w0} -> {w}"
    );
    assert!(centre_gap().abs() < 0.6, "centred again: {}", centre_gap());
}

/// The style attribute values the dropdown went through since `observe`:
/// each record's old value, and the value it ends at.
struct Styles(js_sys::Object);

impl Styles {
    fn observe(el: &web_sys::Element) -> Self {
        let f = js_sys::Function::new_with_args(
            "el",
            "const seen = { el, list: [] }; \
             seen.obs = new MutationObserver(rs => { for (const r of rs) seen.list.push(r.oldValue || ''); }); \
             seen.obs.observe(el, { attributes: true, attributeOldValue: true, attributeFilter: ['style'] }); \
             return seen;",
        );
        Self(
            f.call1(&wasm_bindgen::JsValue::NULL, el)
                .unwrap()
                .unchecked_into(),
        )
    }

    /// Every value since `observe`, records not yet delivered included.
    fn taken(&self) -> Vec<String> {
        let f = js_sys::Function::new_with_args(
            "seen",
            "for (const r of seen.obs.takeRecords()) seen.list.push(r.oldValue || ''); \
             seen.obs.disconnect(); \
             if (seen.list.length) seen.list.push(seen.el.getAttribute('style') || ''); \
             return seen.list;",
        );
        let list: js_sys::Array = f
            .call1(&wasm_bindgen::JsValue::NULL, &self.0)
            .unwrap()
            .unchecked_into();
        list.iter().map(|v| v.as_string().unwrap()).collect()
    }
}

/// A `<style>` sheet with `css` in it, removed on drop.
struct Sheet(web_sys::Element);

impl Sheet {
    fn new(css: &str) -> Self {
        let el = bdoc().create_element("style").unwrap();
        el.set_text_content(Some(css));
        bdoc().head().unwrap().append_child(&el).unwrap();
        Self(el)
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.0.remove();
    }
}

/// #3690's case: `nowrap` text past a dropdown's fractional CSS
/// `max-width`, the trigger an odd width so the measuring `left: 50%` and
/// the placed `left` have different fractions. A card moved by whole pixels
/// places it again and does not measure it again: no style it goes through
/// lacks the placement's `box-sizing` (a measurement takes the placement
/// back first). Each font size moves the overflow's fraction. Passes before
/// the fix too: it pins the measurement the fix's comment rests on.
#[page_test]
async fn a_move_with_fractional_overflow_does_not_measure_again() {
    for size in [13.1_f64, 13.37, 14.2, 15.55, 16.9] {
        let _sheet = Sheet::new(&format!(
            "[data-probe=root] .rinch-popover__dropdown {{ min-width: 0; \
             max-width: 120.4px; white-space: nowrap; font-size: {size}px; }}"
        ));
        let left = Signal::new(200.0);
        build(41.0, left, Signal::new(String::new()));
        frames(2).await;
        let dd = dropdown();
        assert!(
            dd.scroll_width() > dd.client_width(),
            "premise: its content runs past it at {size}px"
        );
        let styles = Styles::observe(&dd);
        let x0 = dd.get_bounding_client_rect().left();
        left.set(203.0);
        frames(3).await;
        let x = dropdown().get_bounding_client_rect().left();
        let seen = styles.taken();
        assert!(
            (x - x0 - 3.0).abs() < 0.6,
            "premise: it followed ({x0} -> {x})"
        );
        assert!(
            seen.iter().all(|s| s.contains("box-sizing")),
            "at {size}px, placed again without a measurement: {seen:?}"
        );
        // The positive control: longer text is measured again, and the
        // observer sees the placement taken back.
        let styles = Styles::observe(&dropdown());
        one("#body-3690").set_text_content(Some(&"word ".repeat(12)));
        frames(4).await;
        let seen = styles.taken();
        assert!(
            seen.iter().any(|s| !s.contains("box-sizing")),
            "positive control at {size}px: a measurement shows: {seen:?}"
        );
    }
}
