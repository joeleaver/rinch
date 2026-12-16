//! Issues #3742 and #3743 in a real browser. An open `Popover` is placed in
//! the page its placement leaves, not in one a page scrollbar that only its
//! unplaced measurement showed had narrowed; and a dropdown that took a
//! narrower width than it was measured at widens back when it has the room
//! again, as Floating UI's unpinned element does. The desktop twin of the
//! second is `rinch/src/app/tests/popover_widen_3743_tests.rs`; desktop's
//! scrollbars are overlays and take no room, so the first is the browser's.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- components::popover_follow_3742::
//! ```

use super::popover_follow_3675::{bdoc, frames, mount, one};
use crate::page_frame::page_test;
use rinch::components::{Popover, PopoverDropdown, PopoverTarget};
use rinch_core::{Component, Signal};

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

fn page() -> web_sys::Element {
    bdoc().document_element().unwrap()
}

fn dropdown() -> web_sys::HtmlElement {
    one("[data-probe=root] .rinch-popover__dropdown")
}

/// An open popover in a card at `card`'s style: a `trigger_w`x20 trigger,
/// placed at `position`, with `width` its `width`, and `body` in its
/// dropdown.
fn build(
    card: Signal<String>,
    trigger_w: f64,
    position: &'static str,
    width: &'static str,
    body: impl Fn(&mut rinch_core::dom::RenderScope) -> rinch_core::dom::NodeHandle + 'static,
) {
    mount(move |scope| {
        let trigger = scope.create_element("div");
        trigger.set_attribute("style", &format!("width: {trigger_w}px; height: 20px;"));
        let b = body(scope);
        let t = PopoverTarget.render(scope, &[trigger]);
        let d = PopoverDropdown.render(scope, &[b]);
        let comp = Popover {
            opened: true,
            position: position.into(),
            width: width.into(),
            ..Default::default()
        }
        .render(scope, &[t, d]);
        comp.set_attribute("data-probe", "root");
        let el = scope.create_element("div");
        let c = el.clone();
        rinch_core::reactive::Effect::new(move || {
            c.set_attribute("style", &format!("{} line-height: 0;", card.get()));
        });
        el.append_child(&comp);
        el
    });
}

/// **Fails before #3742:** measured unplaced, under a trigger at the page's
/// bottom right, the dropdown runs past both edges and the page shows its
/// scrollbars; its placement (flipped up, shifted left) takes them away.
/// It was placed in the viewport they had narrowed, a scrollbar's width
/// further in from the right edge than the collision padding; nothing woke
/// once they went, as the published viewport never saw them. It is placed
/// in the page its placement leaves: the padding from the edge.
#[page_test]
async fn a_scrollbar_only_its_measurement_shows_does_not_move_its_place() {
    let _page = Sheet::new("html { overflow: auto !important; }");
    let (full_w, full_h) = (page().client_width() as f64, page().client_height() as f64);
    let card = format!(
        "position: absolute; left: {}px; top: {}px;",
        full_w - 60.0,
        full_h - 40.0
    );
    build(Signal::new(card), 60.0, "bottom", "", |scope| {
        let b = scope.create_element("div");
        b.set_attribute("style", "width: 240px; height: 150px;");
        b
    });
    frames(4).await;
    let dd = dropdown();
    let r = dd.get_bounding_client_rect();
    let t = one("[data-probe=root] .rinch-popover__target").get_bounding_client_rect();
    assert!(r.bottom() <= t.top() + 0.5, "premise: flipped above");
    assert_eq!(
        page().client_width() as f64,
        full_w,
        "premise: no page scrollbar once placed"
    );
    let right = r.right();
    {
        // Measured, it is laid out unplaced on its caller's side, where it
        // runs past the page's bottom and right edges: the page shows its
        // scrollbars, and the vertical one takes room across.
        let root = one("[data-probe=root]");
        let classes = root.get_attribute("class").unwrap_or_default();
        let placed = dd.get_attribute("style").unwrap_or_default();
        root.set_attribute(
            "class",
            &classes.replace("rinch-popover--top", "rinch-popover--bottom"),
        )
        .unwrap();
        dd.set_attribute("style", "").unwrap();
        let unplaced = page().client_width() as f64;
        dd.set_attribute("style", &placed).unwrap();
        root.set_attribute("class", &classes).unwrap();
        assert!(
            unplaced < full_w,
            "premise: the engine's scrollbar takes room ({unplaced} of {full_w})"
        );
    }
    assert!(
        (right - (full_w - 8.0)).abs() < 0.6,
        "the collision padding from the page's edge: right {right} in {full_w}"
    );
}

/// **Fails before #3743:** a caller's shrink-to-fit `width: auto` under a
/// 300px trigger 120px past the page's left edge is shifted into the page,
/// and has less room in its containing block (the trigger) there: it
/// narrows, and that width became the `max-width` written. With the trigger
/// back at the edge it kept it. It widens back to the width it was measured
/// at, and narrows again in less room.
#[page_test]
async fn a_shrink_to_fit_dropdown_widens_again_when_it_has_the_room() {
    let card = Signal::new("position: fixed; top: 40px; left: -120px;".to_string());
    build(card, 300.0, "bottom-start", "auto", |scope| {
        let p = scope.create_element("p");
        p.set_text(&"word ".repeat(80));
        p
    });
    frames(3).await;
    let narrow = dropdown().get_bounding_client_rect().width();
    assert!(
        dropdown().get_bounding_client_rect().left() >= 0.0,
        "premise: shifted into the page"
    );
    assert!(
        narrow < 299.5,
        "premise: narrower where it is placed ({narrow})"
    );
    card.set("position: fixed; top: 40px; left: 0px;".to_string());
    frames(4).await;
    let r = dropdown().get_bounding_client_rect();
    assert!(
        r.left().abs() < 0.6,
        "premise: at the trigger's start ({})",
        r.left()
    );
    assert!(
        (r.width() - 300.0).abs() < 0.6,
        "widened back to its measured width: {narrow} -> {}",
        r.width()
    );
    card.set("position: fixed; top: 40px; left: -120px;".to_string());
    frames(4).await;
    let w = dropdown().get_bounding_client_rect().width();
    assert!(
        (w - narrow).abs() < 0.6,
        "narrowed again: {w} against {narrow}"
    );
}
