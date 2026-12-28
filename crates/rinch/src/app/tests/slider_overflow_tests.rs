//! A `Slider` is no wider than its box to the scroll container around it,
//! whatever its value: the full-width wrapper that carries the thumb never
//! reaches past the track's end.

use super::*;
use crate::app::hit_testing::painted_element_box;
use rinch_components::Slider;
use rinch_core::{Component, Signal};

/// The scroller's `(scroll_width, client width)` and the thumb anchor's
/// painted left edge, for a 0..100 slider at `value` in a padded 200px track.
fn laid_out(dir: &'static str, value: f64) -> (f64, f32) {
    let slots: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
    let slots_in = slots.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let page = scope.create_element("div");
        page.set_attribute("dir", "ltr");
        let scroller = scope.create_element("div");
        scroller.set_attribute("dir", dir);
        scroller.set_attribute(
            "style",
            "width: 200px; height: 60px; padding: 20px; overflow-y: auto",
        );
        let slider = Slider {
            value_signal: Some(Signal::new(value)),
            ..Default::default()
        }
        .render(scope, &[]);
        scroller.append_child(&slider);
        page.append_child(&scroller);
        *slots_in.borrow_mut() = Some(scroller);
        page
    });
    app.mount_component(400.0, 300.0);
    {
        let mut d = app.doc.as_ref().unwrap().borrow_mut();
        d.load_css("body { margin: 0 } * { box-sizing: content-box }");
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    let scroller = slots.borrow_mut().take().expect("mounted");
    fn walk(node: &NodeHandle) -> Option<NodeHandle> {
        let class = node.get_attribute("class").unwrap_or_default();
        if class == "rinch-slider__thumb-anchor" {
            return Some(node.clone());
        }
        node.children().iter().find_map(walk)
    }
    let anchor = walk(&scroller).expect("the thumb's anchor").node_id().0;
    let d = app.doc.as_ref().unwrap().borrow();
    (
        scroller.scroll_width(),
        painted_element_box(&d.tree, anchor).0,
    )
}

#[test]
fn no_value_makes_a_slider_scroll_sideways() {
    for (dir, value, at) in [
        ("ltr", 0.0, 20.0),
        ("ltr", 50.0, 120.0),
        ("ltr", 100.0, 220.0),
        ("rtl", 0.0, 220.0),
        ("rtl", 50.0, 120.0),
        ("rtl", 100.0, 20.0),
    ] {
        let (scroll_width, anchor) = laid_out(dir, value);
        assert_eq!(
            scroll_width, 240.0,
            "{dir} at {value}: the scroller's own width"
        );
        assert!(
            (anchor - at).abs() < 0.5,
            "{dir} at {value}: the thumb at {anchor}, not {at}"
        );
    }
}
