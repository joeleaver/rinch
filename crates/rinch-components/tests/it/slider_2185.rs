//! `Slider` (#2185): the label follows the value, `onchange` reports value
//! changes rather than drag frames, `onchange_end` commits, the WAI-ARIA keys
//! and attributes, the uncontrolled value, `show_label_on_hover`, marks.
//!
//! The track is 200 px wide at x = 0 (`common::click_at`'s element), so a
//! pointer at x is the fraction x / 200 of the range. Values are picked off
//! the slider's starting value and off the ends, where a broken drag and a
//! working one would agree.

use std::cell::RefCell;
use std::rc::Rc;

use rinch_components::slider::{Slider, SliderMark};
use rinch_core::dom::traits::DomTree;
use rinch_core::dom::{NodeHandle, RenderScope, mock::MockDomDocument};
use rinch_core::events::{
    Drag, EventHandlerId, KeyEventData, dispatch_event, dispatch_key_handler, finish_drag,
    update_drag,
};
use rinch_core::{Component, Signal, ValueCallback};

use crate::common::{click_at, find_by_class, handler, has_class, sheet, strip_comments};

type Log = Rc<RefCell<Vec<String>>>;

struct Fixture {
    _doc: Rc<RefCell<MockDomDocument>>,
    _scope: RenderScope,
    root: NodeHandle,
    log: Log,
}

impl Fixture {
    /// Mounts the slider `build` returns, with `onchange` and `onchange_end`
    /// recording into the log as `change:<v>` / `end:<v>`.
    fn mount(build: impl FnOnce() -> Slider) -> Self {
        let log: Log = Rc::default();
        let doc = Rc::new(RefCell::new(MockDomDocument::new()));
        let body = doc.borrow().body();
        let mut scope = RenderScope::new(doc.clone(), body);
        let (a, b) = (log.clone(), log.clone());
        let mut slider = build();
        let app_change = slider.onchange.take();
        slider.onchange = Some(ValueCallback::new(move |v: f64| {
            a.borrow_mut().push(format!("change:{v}"));
            if let Some(cb) = &app_change {
                cb.invoke(v);
            }
        }));
        slider.onchange_end = Some(ValueCallback::new(move |v: f64| {
            b.borrow_mut().push(format!("end:{v}"))
        }));
        let root = slider.render(&mut scope, &[]);
        Self {
            _doc: doc,
            _scope: scope,
            root,
            log,
        }
    }

    /// A slider over `signal` whose `onchange` writes it back (controlled).
    fn controlled(signal: Signal<f64>) -> Self {
        Self::mount(|| Slider {
            value_signal: Some(signal),
            onchange: Some(ValueCallback::new(move |v| signal.set(v))),
            label: "{value}%".into(),
            ..Default::default()
        })
    }

    fn take_log(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }

    fn press_at(&self, x: f32) {
        click_at(x / 200.0, 0.5);
        dispatch_event(handler(&self.root, "rinch-slider__overlay", "data-rid"));
    }

    fn key(&self, key: &str) -> bool {
        let id: u64 = self
            .root
            .get_attribute("data-onkeydown")
            .expect("the slider takes keys")
            .parse()
            .unwrap();
        dispatch_key_handler(
            EventHandlerId(id as _),
            &KeyEventData::new(key, key).with_target(Some(self.root.node_id())),
        )
    }

    fn label(&self) -> Option<String> {
        find_by_class(&self.root, "rinch-slider__label").map(|l| text_of(&l))
    }

    fn thumb_transform(&self) -> Option<String> {
        style_of(
            &find_by_class(&self.root, "rinch-slider__thumb-wrapper").unwrap(),
            "transform",
        )
    }
}

/// The inline `property` the node's `style` attribute carries.
fn style_of(node: &NodeHandle, property: &str) -> Option<String> {
    node.get_attribute("style")?.split(';').find_map(|decl| {
        let (name, value) = decl.split_once(':')?;
        (name.trim() == property).then(|| value.trim().to_string())
    })
}

fn text_of(node: &NodeHandle) -> String {
    node.text_content().unwrap_or_default()
}

#[test]
fn the_label_follows_the_value_signal() {
    let signal = Signal::new(30.0);
    let f = Fixture::controlled(signal);
    assert_eq!(f.label().as_deref(), Some("30%"));
    signal.set(64.0);
    assert_eq!(f.label().as_deref(), Some("64%"), "written once at render");
    assert_eq!(f.root.get_attribute("aria-valuenow").as_deref(), Some("64"));
    assert_eq!(
        f.root.get_attribute("aria-valuetext").as_deref(),
        Some("64%")
    );
}

#[test]
fn label_fn_formats_the_label() {
    let signal = Signal::new(0.5);
    let f = Fixture::mount(|| Slider {
        min: Some(0.0),
        max: Some(1.0),
        step: Some(0.05),
        value_signal: Some(signal),
        label_fn: Some(Rc::new(|v: f64| format!("{:.0} percent", v * 100.0))),
        ..Default::default()
    });
    assert_eq!(f.label().as_deref(), Some("50 percent"));
    signal.set(0.25);
    assert_eq!(f.label().as_deref(), Some("25 percent"));
}

#[test]
fn a_drag_reports_value_changes_not_frames_and_commits_at_the_release() {
    let signal = Signal::new(10.0);
    let f = Fixture::controlled(signal);
    f.press_at(100.0);
    assert_eq!(f.take_log(), ["change:50"]);
    // Three frames inside the step at 60 (x 119..121 is 59.5..60.5).
    update_drag(119.5, 100.0);
    update_drag(120.0, 100.0);
    update_drag(120.6, 100.0);
    // One frame back on the same value, then a new one.
    update_drag(140.0, 100.0);
    assert_eq!(f.take_log(), ["change:60", "change:70"]);
    assert_eq!(signal.get(), 70.0);
    finish_drag(140.0, 100.0);
    assert_eq!(f.take_log(), ["end:70"], "one commit, at the release");
    assert!(!Drag::is_active());
}

#[test]
fn a_press_on_the_current_value_reports_no_change() {
    let signal = Signal::new(50.0);
    let f = Fixture::controlled(signal);
    f.press_at(100.0);
    assert_eq!(f.take_log(), Vec::<String>::new());
    finish_drag(100.0, 100.0);
    assert_eq!(f.take_log(), ["end:50"]);
}

#[test]
fn a_drag_the_runtime_cancels_still_commits_the_value_it_reported() {
    let signal = Signal::new(10.0);
    let f = Fixture::controlled(signal);
    f.press_at(60.0);
    update_drag(80.0, 100.0);
    assert_eq!(f.take_log(), ["change:30", "change:40"]);
    Drag::cancel();
    assert_eq!(f.take_log(), ["end:40"]);
    assert!(!has_class(&f.root, "rinch-slider--dragging"));
}

#[test]
fn the_label_stays_up_while_dragging() {
    let f = Fixture::controlled(Signal::new(10.0));
    f.press_at(100.0);
    assert!(has_class(&f.root, "rinch-slider--dragging"));
    finish_drag(100.0, 100.0);
    assert!(!has_class(&f.root, "rinch-slider--dragging"));
}

#[test]
fn the_slider_is_a_wai_aria_slider_and_a_tab_stop() {
    let f = Fixture::mount(|| Slider {
        min: Some(-10.0),
        max: Some(40.0),
        value: Some(15.0),
        thumb_label: "Volume".into(),
        ..Default::default()
    });
    let r = &f.root;
    assert_eq!(r.get_attribute("role").as_deref(), Some("slider"));
    assert_eq!(r.get_attribute("tabindex").as_deref(), Some("0"));
    assert_eq!(r.get_attribute("aria-valuemin").as_deref(), Some("-10"));
    assert_eq!(r.get_attribute("aria-valuemax").as_deref(), Some("40"));
    assert_eq!(r.get_attribute("aria-valuenow").as_deref(), Some("15"));
    assert_eq!(r.get_attribute("aria-label").as_deref(), Some("Volume"));
    assert_eq!(
        r.get_attribute("aria-valuetext"),
        None,
        "the number says it"
    );
}

#[test]
fn the_keys_step_the_value_and_report_each_step() {
    let signal = Signal::new(40.0);
    let f = Fixture::controlled(signal);
    assert!(f.key("ArrowRight"));
    assert!(f.key("ArrowUp"));
    assert_eq!(signal.get(), 42.0);
    assert!(f.key("ArrowLeft"));
    assert!(f.key("ArrowDown"));
    assert!(f.key("PageUp"));
    assert_eq!(signal.get(), 50.0, "a tenth of the range");
    assert!(f.key("PageDown"));
    assert!(f.key("End"));
    assert_eq!(
        f.take_log(),
        [
            "change:41",
            "end:41",
            "change:42",
            "end:42",
            "change:41",
            "end:41",
            "change:40",
            "end:40",
            "change:50",
            "end:50",
            "change:40",
            "end:40",
            "change:100",
            "end:100",
        ]
    );
    assert!(
        f.key("ArrowRight"),
        "taken at the end, so the page does not scroll"
    );
    assert_eq!(f.take_log(), Vec::<String>::new(), "but nothing moved");
    assert!(f.key("Home"));
    assert_eq!(signal.get(), 0.0);
    assert_eq!(f.root.get_attribute("aria-valuenow").as_deref(), Some("0"));
}

#[test]
fn keys_the_slider_does_not_bind_are_left_alone() {
    let signal = Signal::new(40.0);
    let f = Fixture::controlled(signal);
    assert!(!f.key("Tab"));
    assert!(!f.key("a"));
    let id: u64 = f
        .root
        .get_attribute("data-onkeydown")
        .unwrap()
        .parse()
        .unwrap();
    let mut ctrl = KeyEventData::new("ArrowRight", "ArrowRight");
    ctrl.ctrl = true;
    assert!(!dispatch_key_handler(EventHandlerId(id as _), &ctrl));
    assert_eq!(signal.get(), 40.0);
}

#[test]
fn an_uncontrolled_slider_moves_on_its_own() {
    let f = Fixture::mount(|| Slider {
        value: Some(20.0),
        step: Some(5.0),
        ..Default::default()
    });
    assert_eq!(f.thumb_transform().as_deref(), Some("translateX(20%)"));
    f.key("ArrowRight");
    assert_eq!(f.thumb_transform().as_deref(), Some("translateX(25%)"));
    assert_eq!(f.label().as_deref(), Some("25"));
    f.press_at(150.0);
    assert_eq!(f.thumb_transform().as_deref(), Some("translateX(75%)"));
    finish_drag(150.0, 100.0);
    assert_eq!(f.take_log(), ["change:25", "end:25", "change:75", "end:75"]);
}

#[test]
fn a_disabled_slider_takes_no_pointer_no_keys_and_no_tab_stop() {
    let f = Fixture::mount(|| Slider {
        disabled: true,
        ..Default::default()
    });
    let overlay = find_by_class(&f.root, "rinch-slider__overlay").unwrap();
    assert_eq!(overlay.get_attribute("data-rid"), None);
    assert_eq!(f.root.get_attribute("data-onkeydown"), None);
    assert_eq!(f.root.get_attribute("tabindex"), None);
    assert_eq!(
        f.root.get_attribute("aria-disabled").as_deref(),
        Some("true")
    );
}

#[test]
fn step_defaults_to_one() {
    let signal = Signal::new(0.0);
    let f = Fixture::controlled(signal);
    f.press_at(66.0); // 33.0 exactly is 66 px; 66.6 px would be 33.3
    update_drag(66.6, 100.0);
    assert_eq!(f.take_log(), ["change:33"]);
    finish_drag(66.6, 100.0);
}

#[test]
fn show_label_on_hover_off_draws_no_label_and_on_gates_the_hover_rule() {
    let off = Fixture::mount(|| Slider {
        label: "{value}%".into(),
        show_label_on_hover: false,
        ..Default::default()
    });
    assert_eq!(off.label(), None);
    assert!(!has_class(&off.root, "rinch-slider--label-on-hover"));
    let on = Fixture::mount(Slider::default);
    assert!(has_class(&on.root, "rinch-slider--label-on-hover"));
    let always = Fixture::mount(|| Slider {
        show_label_on_hover: false,
        label_always_on: true,
        ..Default::default()
    });
    assert_eq!(always.label().as_deref(), Some("0"));
    assert!(!has_class(&always.root, "rinch-slider--label-on-hover"));
}

/// Every rule that reveals the label on `:hover` asks for the class; the
/// sheet used to show it on any hovered slider that had a label.
#[test]
fn the_sheet_shows_the_label_on_hover_only_with_the_class() {
    let css = strip_comments(&sheet());
    let mut checked = 0;
    for rule in css.split('}') {
        let Some((prelude, body)) = rule.split_once('{') else {
            continue;
        };
        if !body.contains("opacity: 1") {
            continue;
        }
        for selector in prelude.split(',') {
            if selector.contains("rinch-slider__label") && selector.contains(":hover") {
                checked += 1;
                assert!(
                    selector.contains(".rinch-slider--label-on-hover:hover"),
                    "{selector:?} shows the label on hover without the class"
                );
            }
        }
    }
    assert_eq!(checked, 1, "the hover rule exists");
}

#[test]
fn marks_fill_up_to_the_value() {
    let signal = Signal::new(30.0);
    let f = Fixture::mount(|| Slider {
        value_signal: Some(signal),
        onchange: Some(ValueCallback::new(move |v| signal.set(v))),
        marks: vec![SliderMark::new(20.0, "20%"), SliderMark::new(50.0, "")],
        ..Default::default()
    });
    let mut dots = Vec::new();
    crate::common::collect_by_class(&f.root, "rinch-slider__mark", &mut dots);
    let filled = |d: &Vec<NodeHandle>| {
        d.iter()
            .map(|n| has_class(n, "rinch-slider__mark--filled"))
            .collect::<Vec<_>>()
    };
    assert_eq!(filled(&dots), [true, false]);
    signal.set(50.0);
    assert_eq!(filled(&dots), [true, true]);
    signal.set(10.0);
    assert_eq!(filled(&dots), [false, false]);
    let wrapper = find_by_class(&f.root, "rinch-slider__mark-wrapper").unwrap();
    assert_eq!(style_of(&wrapper, "left").as_deref(), Some("20%"));
    assert!(has_class(&f.root, "rinch-slider--with-mark-labels"));
}

#[test]
fn inverted_fills_from_the_thumb_to_the_end() {
    let f = Fixture::mount(|| Slider {
        value: Some(25.0),
        inverted: true,
        ..Default::default()
    });
    let bar = find_by_class(&f.root, "rinch-slider__bar").unwrap();
    assert_eq!(style_of(&bar, "transform").as_deref(), Some("scaleX(0.75)"));
    assert!(has_class(&f.root, "rinch-slider--inverted"));
}

// ── Right to left (#3666) ──────────────────────────────────────────────
//
// The mock has no styles: its direction is the nearest `dir` attribute, so
// these set `dir="rtl"` on the slider's root.

/// The bar's transform-origin rule for a right-to-left slider (and inverted).
fn bar_origin_rule(selector: &str) -> Option<String> {
    let css = strip_comments(&sheet());
    css.split('}').find_map(|rule| {
        let (prelude, body) = rule.split_once('{')?;
        (prelude.trim() == selector).then(|| body.trim().to_string())
    })
}

/// In a right-to-left slider Left steps up and Right steps down (Chrome's
/// range input, Mantine's Slider), Up and Down do not flip, and the thumb is
/// drawn from the right: at 45 of 0..100 it is 45% in from the right edge.
#[test]
fn right_to_left_flips_the_horizontal_arrows_and_the_thumb() {
    let signal = Signal::new(40.0);
    let f = Fixture::controlled(signal);
    f.root.set_attribute("dir", "rtl");
    assert!(f.key("ArrowLeft"));
    assert_eq!(signal.get(), 41.0, "Left steps up");
    assert!(f.key("ArrowRight"));
    assert!(f.key("ArrowRight"));
    assert_eq!(signal.get(), 39.0, "Right steps down");
    assert!(f.key("ArrowUp"));
    assert_eq!(signal.get(), 40.0, "Up is not flipped");
    assert!(has_class(&f.root, "rinch-slider--rtl"));
    assert_eq!(f.thumb_transform().as_deref(), Some("translateX(-40%)"));
    assert_eq!(
        f.take_log(),
        [
            "change:41",
            "end:41",
            "change:40",
            "end:40",
            "change:39",
            "end:39",
            "change:40",
            "end:40"
        ]
    );

    // Back to left to right: the next key reads the direction again.
    f.root.set_attribute("dir", "ltr");
    assert!(f.key("ArrowRight"));
    assert_eq!(signal.get(), 41.0);
    assert!(!has_class(&f.root, "rinch-slider--rtl"));
    assert_eq!(f.thumb_transform().as_deref(), Some("translateX(41%)"));
}

/// A press reads the track from the right: 50 px in from the left of a
/// 200 px track is three quarters of the way from `min`, and a drag frame
/// the same.
#[test]
fn right_to_left_reads_a_press_and_a_drag_from_the_right() {
    let signal = Signal::new(10.0);
    let f = Fixture::controlled(signal);
    f.root.set_attribute("dir", "rtl");
    f.press_at(50.0);
    update_drag(160.0, 100.0);
    finish_drag(160.0, 100.0);
    assert_eq!(f.take_log(), ["change:75", "change:20", "end:20"]);
}

/// A change of direction between inputs is drawn when the backend reports
/// it through the root's direction signal (#3735), with nothing moved on
/// screen: the root gets the class the bar's origin rule reads, the thumb is
/// drawn from the right and the marks are placed from the right. A bounds
/// report that moves the anchor, which is what the slider used to read the
/// direction from, draws nothing by itself.
#[test]
fn a_direction_change_is_drawn_when_the_backend_reports_it() {
    let signal = Signal::new(30.0);
    let f = Fixture::mount(|| Slider {
        value_signal: Some(signal),
        marks: vec![SliderMark::new(20.0, "")],
        ..Default::default()
    });
    let wrapper = find_by_class(&f.root, "rinch-slider__mark-wrapper").unwrap();
    assert_eq!(style_of(&wrapper, "left").as_deref(), Some("20%"));
    assert_eq!(f.thumb_transform().as_deref(), Some("translateX(30%)"));

    f.root.set_attribute("dir", "rtl");
    assert!(
        !has_class(&f.root, "rinch-slider--rtl"),
        "nothing read it yet"
    );
    let anchor = find_by_class(&f.root, "rinch-slider__thumb-anchor").unwrap();
    rinch_core::reactive::update_bounds_signals(f.root.doc_key(), |id| {
        (id == anchor.node_id().0).then_some((200.0, 0.0, 0.0, 16.0))
    });
    assert!(
        !has_class(&f.root, "rinch-slider--rtl"),
        "a box that moved is not a direction"
    );
    // What a backend's refresh publishes: the root's computed direction.
    let root = f.root.clone();
    rinch_core::reactive::update_direction_signals(f.root.doc_key(), |id| {
        (id == root.node_id().0)
            .then(|| root.computed_rtl())
            .flatten()
    });
    assert!(has_class(&f.root, "rinch-slider--rtl"));
    assert_eq!(f.thumb_transform().as_deref(), Some("translateX(-30%)"));
    assert_eq!(style_of(&wrapper, "left").as_deref(), Some("80%"));
    assert_eq!(f.take_log(), Vec::<String>::new(), "no value changed");

    f.root.set_attribute("dir", "ltr");
    rinch_core::reactive::update_direction_signals(f.root.doc_key(), |id| {
        (id == root.node_id().0)
            .then(|| root.computed_rtl())
            .flatten()
    });
    assert!(!has_class(&f.root, "rinch-slider--rtl"), "and back");
    assert_eq!(f.thumb_transform().as_deref(), Some("translateX(30%)"));
    assert_eq!(style_of(&wrapper, "left").as_deref(), Some("20%"));
}

/// The sheet grows a right-to-left bar from the right, and an inverted one
/// from the left.
#[test]
fn the_sheet_grows_a_right_to_left_bar_from_the_right() {
    assert_eq!(
        bar_origin_rule(".rinch-slider--rtl .rinch-slider__bar").as_deref(),
        Some("transform-origin: right;")
    );
    assert_eq!(
        bar_origin_rule(".rinch-slider--rtl.rinch-slider--inverted .rinch-slider__bar").as_deref(),
        Some("transform-origin: left;")
    );
}
