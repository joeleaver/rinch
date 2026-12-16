//! A Tab-focused `Slider` takes its keys through the runtime's key path
//! (#3667), and reads them, and draws itself, in its direction (#3666).
//!
//! `rinch-components`' own tests call the slider's `data-onkeydown` handler by
//! id. These drive the real path the desktop loop drives: Tab moves the focus
//! to the slider (`role="slider"`, `tabindex="0"`), and the arrows go through
//! `handle_event`'s key dispatch to the focused element's key handler. A key
//! the slider takes must not also scroll the page, so the page here is larger
//! than the window on both axes, and a focused plain `tabindex` box scrolling
//! it with the same keys is the positive control.

use super::*;
use crate::app::hit_testing::painted_element_box;
use rinch_components::Slider;
use rinch_core::dom::traits::DomTree;
use rinch_core::{Component, Signal, ValueCallback};

const VP: (u32, u32) = (400, 300);

struct Fixture {
    app: RinchApp,
    value: Signal<f64>,
    slider: NodeHandle,
    after: NodeHandle,
}

/// A 200 px controlled `Slider` (0..100 at `start`) in a page `dir` with
/// `page_style`, then a 20 px `tabindex` box, the next Tab stop.
fn mount(dir: &'static str, page_style: &'static str, start: f64) -> Fixture {
    let value = Signal::new(start);
    let slots: Rc<RefCell<Option<(NodeHandle, NodeHandle)>>> = Rc::default();
    let slots_in = slots.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let page = scope.create_element("div");
        page.set_attribute("dir", dir);
        page.set_attribute("style", page_style);
        let holder = scope.create_element("div");
        holder.set_attribute("style", "width: 200px; height: 40px");
        let slider = Slider {
            value_signal: Some(value),
            onchange: Some(ValueCallback::new(move |v| value.set(v))),
            ..Default::default()
        }
        .render(scope, &[]);
        holder.append_child(&slider);
        page.append_child(&holder);
        let after = scope.create_element("div");
        after.set_attribute("tabindex", "0");
        after.set_attribute("style", "width: 20px; height: 20px");
        page.append_child(&after);
        *slots_in.borrow_mut() = Some((slider, after));
        page
    });
    app.set_smooth_wheel_scroll(false);
    app.mount_component(VP.0 as f32, VP.1 as f32);
    {
        let mut d = app.doc.as_ref().unwrap().borrow_mut();
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    // The frame the anchor's first on-screen box asks for (the direction it
    // reads there is drawn in the next one).
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let (slider, after) = slots.borrow_mut().take().expect("mounted");
    Fixture {
        app,
        value,
        slider,
        after,
    }
}

impl Fixture {
    fn press(&mut self, key: KeyCode) {
        for ev in [
            PlatformEvent::KeyDown {
                key,
                logical_key: None,
                text: None,
                modifiers: Modifiers::default(),
                repeat: KeyRepeat::Fresh,
            },
            PlatformEvent::KeyUp {
                key,
                logical_key: None,
                modifiers: Modifiers::default(),
            },
        ] {
            self.app.handle_event(ev, VP, 1.0);
        }
        self.app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    }

    /// The page's scroll offset: `<body>` is the page's scroller.
    fn page_scroll(&self) -> (f64, f64) {
        let d = self.app.doc.as_ref().unwrap().borrow();
        let body = d.body().0;
        d.tree.get(body).unwrap().scroll_offset
    }

    /// The painted `(left, right)` of the first `.class` box, in px from the
    /// slider's left edge.
    fn span_of(&self, class: &str) -> (f32, f32) {
        let d = self.app.doc.as_ref().unwrap().borrow();
        let node = d
            .tree
            .nodes
            .iter()
            .find(|(_, n)| {
                n.attributes()
                    .get("class")
                    .is_some_and(|c| c.split_whitespace().any(|c| c == class))
            })
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!(".{class}"));
        let (sx, _, _, _) = painted_element_box(&d.tree, self.slider.node_id().0);
        let (x, _, w, _) = painted_element_box(&d.tree, node);
        (x - sx, x + w - sx)
    }

    /// Where the thumb's centre is drawn, in px from the slider's left edge.
    fn thumb_center(&self) -> f32 {
        let (l, r) = self.span_of("rinch-slider__thumb");
        (l + r) / 2.0
    }
}

/// Tab focuses the slider; ArrowRight and ArrowDown through the runtime's
/// key path move its value and scroll nothing. The same keys on the next Tab
/// stop scroll the page, so the slider's zero scroll is its own doing.
#[test]
fn a_tab_focused_slider_takes_the_arrows_and_the_page_does_not_scroll() {
    let mut f = mount("ltr", "width: 3000px; height: 3000px", 50.0);
    f.press(KeyCode::Tab);
    assert_eq!(f.app.focus_target, FocusTarget::Node(f.slider.node_id().0));
    f.press(KeyCode::ArrowRight);
    assert_eq!(f.value.get(), 51.0);
    f.press(KeyCode::ArrowDown);
    f.press(KeyCode::ArrowDown);
    assert_eq!(f.value.get(), 49.0);
    f.press(KeyCode::End);
    assert_eq!(f.value.get(), 100.0);
    f.press(KeyCode::ArrowRight);
    assert_eq!(f.value.get(), 100.0, "held at max, and still taken");
    assert_eq!(
        f.page_scroll(),
        (0.0, 0.0),
        "the slider's keys scroll nothing"
    );

    f.press(KeyCode::Tab);
    assert_eq!(f.app.focus_target, FocusTarget::Node(f.after.node_id().0));
    f.press(KeyCode::ArrowRight);
    f.press(KeyCode::ArrowDown);
    assert_eq!(
        f.page_scroll(),
        (40.0, 40.0),
        "the control: the page scrolls"
    );
    assert_eq!(f.value.get(), 100.0);
}

/// In a `dir="rtl"` page the slider is drawn from the right (25 of 0..100 is
/// a quarter of the way in from the right edge) before any input, and
/// ArrowRight, pressed on the Tab-focused slider, steps it down and moves the
/// thumb right.
#[test]
fn a_right_to_left_slider_is_drawn_and_keyed_from_the_right() {
    let mut f = mount("rtl", "", 25.0);
    let center = f.thumb_center();
    assert!(
        (center - 150.0).abs() < 1.0,
        "the thumb is drawn at {center} px from the left"
    );
    let (l, r) = f.span_of("rinch-slider__bar");
    assert!(
        (l - 150.0).abs() < 1.0 && (r - 200.0).abs() < 1.0,
        "the bar fills from the right: {l}..{r}"
    );
    f.press(KeyCode::Tab);
    assert_eq!(f.app.focus_target, FocusTarget::Node(f.slider.node_id().0));
    f.press(KeyCode::ArrowRight);
    assert_eq!(f.value.get(), 24.0);
    let moved = f.thumb_center();
    assert!(
        (moved - 152.0).abs() < 1.0,
        "Right moves the thumb right: {moved}"
    );
    f.press(KeyCode::ArrowLeft);
    f.press(KeyCode::ArrowLeft);
    assert_eq!(f.value.get(), 26.0);

    let ltr = mount("ltr", "", 25.0);
    let center = ltr.thumb_center();
    assert!((center - 50.0).abs() < 1.0, "left to right: {center}");
    let (l, r) = ltr.span_of("rinch-slider__bar");
    assert!(
        l.abs() < 1.0 && (r - 50.0).abs() < 1.0,
        "left to right, from the left: {l}..{r}"
    );
}
