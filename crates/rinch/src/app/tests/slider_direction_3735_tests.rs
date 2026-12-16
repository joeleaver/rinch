//! A `Slider` sees a change of direction in the frame that makes it, even
//! when the change moves nothing on screen (#3735).
//!
//! The slider used to read its direction at each input and whenever its
//! thumb's anchor moved (a flip moves the anchor to the other end of the
//! track). In a zero-width slider the anchor sits at the same place at either
//! end, so a flip moved nothing and the slider kept drawing the old direction
//! until the next key or press. It now follows the root's
//! `NodeHandle::computed_rtl_signal`, which the desktop runtime refreshes
//! after each layout pass.

use super::*;
use crate::app::hit_testing::painted_element_box;
use rinch_components::{Slider, SliderMark};
use rinch_core::{Component, Signal};

const VP: (u32, u32) = (400, 300);

struct Fixture {
    app: RinchApp,
    page: NodeHandle,
    /// The slider's parent, where a test flips the direction: a box that
    /// stays at the page's left edge in either direction.
    holder: NodeHandle,
    slider: NodeHandle,
}

/// A controlled `Slider` (0..100 at 30, a mark at 20) in a `holder_style`
/// box (`dir="ltr"`), on a left-to-right page, after one frame.
fn mount(holder_style: &'static str) -> Fixture {
    let value = Signal::new(30.0);
    let slots: Rc<RefCell<Option<[NodeHandle; 3]>>> = Rc::default();
    let slots_in = slots.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let page = scope.create_element("div");
        page.set_attribute("dir", "ltr");
        let holder = scope.create_element("div");
        holder.set_attribute("dir", "ltr");
        holder.set_attribute("style", holder_style);
        let slider = Slider {
            value_signal: Some(value),
            marks: vec![SliderMark::new(20.0, "")],
            ..Default::default()
        }
        .render(scope, &[]);
        holder.append_child(&slider);
        page.append_child(&holder);
        *slots_in.borrow_mut() = Some([page.clone(), holder.clone(), slider]);
        page
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    {
        let mut d = app.doc.as_ref().unwrap().borrow_mut();
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let [page, holder, slider] = slots.borrow_mut().take().expect("mounted");
    Fixture {
        app,
        page,
        holder,
        slider,
    }
}

impl Fixture {
    fn frame(&mut self) -> bool {
        self.app.resolve_and_repaint(VP.0 as f32, VP.1 as f32)
    }

    fn first(&self, class: &str) -> NodeHandle {
        fn walk(node: &NodeHandle, class: &str) -> Option<NodeHandle> {
            let classes = node.get_attribute("class").unwrap_or_default();
            if classes.split_whitespace().any(|c| c == class) {
                return Some(node.clone());
            }
            node.children().iter().find_map(|c| walk(c, class))
        }
        walk(&self.slider, class).unwrap_or_else(|| panic!(".{class}"))
    }

    fn style_of(&self, class: &str, property: &str) -> Option<String> {
        self.first(class)
            .get_attribute("style")?
            .split(';')
            .find_map(|decl| {
                let (name, value) = decl.split_once(':')?;
                (name.trim() == property).then(|| value.trim().to_string())
            })
    }

    fn drawn_rtl(&self) -> bool {
        self.slider
            .get_attribute("class")
            .unwrap_or_default()
            .split_whitespace()
            .any(|c| c == "rinch-slider--rtl")
    }

    /// The thumb anchor's painted box.
    fn anchor_box(&self) -> (f32, f32, f32, f32) {
        let d = self.app.doc.as_ref().unwrap().borrow();
        let id = self.first("rinch-slider__thumb-anchor").node_id().0;
        painted_element_box(&d.tree, id)
    }
}

/// **Fails before #3735.** A zero-width slider's box flips to `dir="rtl"`:
/// its thumb's anchor stays where it was (it is at both ends at once), and
/// the slider is still drawn right to left in that frame: the root's class,
/// the thumb's translate and the mark's place. Flipping back is drawn the
/// same way.
#[test]
fn a_direction_flip_that_moves_nothing_is_drawn_in_its_frame() {
    let mut f = mount("width: 0; height: 40px");
    assert!(!f.drawn_rtl());
    assert_eq!(
        f.style_of("rinch-slider__thumb-wrapper", "transform")
            .as_deref(),
        Some("translateX(30%)")
    );
    let before = f.anchor_box();

    f.holder.set_attribute("dir", "rtl");
    assert!(f.frame(), "the restyle is a frame of work");
    assert_eq!(f.anchor_box(), before, "the flip moved nothing on screen");
    assert!(f.drawn_rtl(), "the flip is drawn in its own frame");
    assert_eq!(
        f.style_of("rinch-slider__thumb-wrapper", "transform")
            .as_deref(),
        Some("translateX(-30%)")
    );
    assert_eq!(
        f.style_of("rinch-slider__mark-wrapper", "left").as_deref(),
        Some("80%")
    );

    f.holder.set_attribute("dir", "ltr");
    f.frame();
    assert!(!f.drawn_rtl(), "and back");
    assert_eq!(
        f.style_of("rinch-slider__mark-wrapper", "left").as_deref(),
        Some("20%")
    );
}

/// A direction set by a style rule (here a class the page's sheet maps to
/// `direction: rtl`, as a media query's rule would) is the same flip.
#[test]
fn a_direction_from_a_style_rule_is_drawn_in_its_frame() {
    let mut f = mount("width: 0; height: 40px");
    f.app
        .doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .load_css(".flipped { direction: rtl; }");
    f.holder.set_attribute("class", "flipped");
    f.holder.remove_attribute("dir");
    f.frame();
    assert!(f.drawn_rtl());
}

/// A frame with nothing to do stays one: the direction signal adds no work
/// to it, and a frame that lays out without flipping the direction redraws
/// nothing of the slider.
#[test]
fn frames_that_change_no_direction_redraw_nothing() {
    let mut f = mount("width: 200px; height: 40px");
    assert!(!f.frame(), "an idle frame does nothing");
    // A marker the slider's draw effect overwrites each time it runs.
    f.slider.set_attribute("aria-valuenow", "marker");
    f.page.set_attribute("style", "padding-left: 10px");
    assert!(f.frame(), "a layout");
    assert_eq!(
        f.slider.get_attribute("aria-valuenow").as_deref(),
        Some("marker"),
        "the slider was not redrawn"
    );
}
