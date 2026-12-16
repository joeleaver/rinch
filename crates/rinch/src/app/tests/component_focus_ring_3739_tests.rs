//! `Checkbox`, `Radio` and `Switch` draw their focus ring for the keyboard
//! only (#3739).
//!
//! Each hides a native `<input>` and rings its visible sibling (the box, the
//! indicator, the track) with a `box-shadow` when the input has the focus. A
//! press focuses that input, as Chrome's mousedown does (on desktop since
//! #3730), and the ring was keyed on `:focus`, so every click drew it. It is
//! keyed on `:focus-visible` now, which a press does not set and Tab does.
//! Measured in Chrome 159 with trusted input, on a native checkbox and radio:
//! a click on the control or on its label's text focuses it without
//! `:focus-visible`; Tab focuses it with `:focus-visible`; a click on the
//! label after Tab leaves it focused without `:focus-visible` (the press on
//! the label blurs it, and the label's activation focuses it again).

use super::hit_testing::painted_element_box;
use super::*;
use rinch_components::{Checkbox, Radio, Switch};
use rinch_core::{Callback, Component};

const VP: (u32, u32) = (800, 600);

type Render = fn(&mut RenderScope, Callback) -> NodeHandle;

/// One component: its name, the classes of its hidden input, of the sibling
/// its ring is drawn on and of its label text, and how to render it.
struct Case {
    name: &'static str,
    input: &'static str,
    ringed: &'static str,
    label: &'static str,
    render: Render,
}

const CASES: [Case; 3] = [
    Case {
        name: "Checkbox",
        input: "rinch-checkbox__input",
        ringed: "rinch-checkbox__box",
        label: "rinch-checkbox__label",
        render: |s, cb| {
            Checkbox {
                label: "Accept".into(),
                onchange: Some(cb),
                ..Default::default()
            }
            .render(s, &[])
        },
    },
    Case {
        name: "Radio",
        input: "rinch-radio__input",
        ringed: "rinch-radio__indicator",
        label: "rinch-radio__label",
        render: |s, cb| {
            Radio {
                label: "Pick".into(),
                onchange: Some(cb),
                ..Default::default()
            }
            .render(s, &[])
        },
    },
    Case {
        name: "Switch",
        input: "rinch-switch__input",
        ringed: "rinch-switch__track",
        label: "rinch-switch__label",
        render: |s, cb| {
            Switch {
                label: "Enable".into(),
                onchange: Some(cb),
                ..Default::default()
            }
            .render(s, &[])
        },
    },
];

/// The component alone, with the default theme and the component sheets
/// loaded.
fn mount(render: Render) -> RinchApp {
    mount_themed(render, rinch_theme::Theme::default())
}

/// The component alone, with `theme` and the component sheets loaded.
fn mount_themed(render: Render, theme: rinch_theme::Theme) -> RinchApp {
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 400px; font-size: 16px; line-height: 20px");
        let node = render(scope, Callback::new(|| {}));
        root.append_child(&node);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(&theme));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    app
}

fn event(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
}

fn press(app: &mut RinchApp, (x, y): (f32, f32)) {
    let button = MouseButton::Left;
    event(app, PlatformEvent::MouseDown { x, y, button });
    event(app, PlatformEvent::MouseUp { x, y, button });
}

fn tab(app: &mut RinchApp) {
    event(
        app,
        PlatformEvent::KeyDown {
            key: KeyCode::Tab,
            logical_key: None,
            text: None,
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Fresh,
        },
    );
    event(
        app,
        PlatformEvent::KeyUp {
            key: KeyCode::Tab,
            logical_key: None,
            modifiers: Modifiers::default(),
        },
    );
}

/// The one node carrying `class`.
fn by_class(app: &RinchApp, class: &str) -> u64 {
    let d = app.doc.as_ref().unwrap().borrow();
    d.tree
        .nodes
        .iter()
        .find(|(_, n)| {
            n.attributes()
                .get("class")
                .is_some_and(|c| c.split_whitespace().any(|k| k == class))
        })
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("no .{class}"))
}

/// The centre of the box `class`'s node is painted in.
fn centre(app: &RinchApp, class: &str) -> (f32, f32) {
    let id = by_class(app, class);
    let d = app.doc.as_ref().unwrap().borrow();
    let (x, y, w, h) = painted_element_box(&d.tree, id);
    assert!(w > 0.0 && h > 0.0, ".{class} has a box");
    (x + w / 2.0, y + h / 2.0)
}

/// Whether the case's hidden input has the DOM focus, and whether its
/// visible sibling draws the ring: a shadow spread past its box (a `0px`
/// spread, `FocusRing::Never`'s, draws nothing).
fn focused_and_ringed(app: &RinchApp, case: &Case) -> (bool, bool) {
    let input = by_class(app, case.input);
    let ringed = by_class(app, case.ringed);
    let d = app.doc.as_ref().unwrap().borrow();
    (
        d.tree.interaction.focused_node == Some(input),
        d.tree
            .get(ringed)
            .unwrap()
            .computed_style
            .box_shadow
            .iter()
            .any(|shadow| shadow.spread_radius > 0.0),
    )
}

#[test]
fn tab_onto_the_input_draws_the_ring() {
    // The positive control for the press tests below: the ring rule is
    // loaded, matches, and paints a shadow the tests can see.
    for case in &CASES {
        let mut app = mount(case.render);
        assert_eq!(
            focused_and_ringed(&app, case),
            (false, false),
            "{}",
            case.name
        );
        tab(&mut app);
        assert_eq!(
            focused_and_ringed(&app, case),
            (true, true),
            "{}",
            case.name
        );
    }
}

#[test]
fn a_press_on_the_control_focuses_it_without_the_ring() {
    for case in &CASES {
        let mut app = mount(case.render);
        let at = centre(&app, case.ringed);
        press(&mut app, at);
        assert_eq!(
            focused_and_ringed(&app, case),
            (true, false),
            "{}",
            case.name
        );
    }
}

#[test]
fn a_press_on_the_label_text_focuses_it_without_the_ring() {
    for case in &CASES {
        let mut app = mount(case.render);
        let at = centre(&app, case.label);
        press(&mut app, at);
        assert_eq!(
            focused_and_ringed(&app, case),
            (true, false),
            "{}",
            case.name
        );
    }
}

#[test]
fn a_press_on_the_label_text_after_tab_drops_the_ring() {
    for case in &CASES {
        let mut app = mount(case.render);
        tab(&mut app);
        assert_eq!(
            focused_and_ringed(&app, case),
            (true, true),
            "{}",
            case.name
        );
        let at = centre(&app, case.label);
        press(&mut app, at);
        assert_eq!(
            focused_and_ringed(&app, case),
            (true, false),
            "{}",
            case.name
        );
    }
}

/// #3749 on the components: a click focuses the hidden input unringed, and
/// the Space that toggles it rings it, as Chrome 159 rings a clicked
/// checkbox after Space.
#[test]
fn space_after_a_press_on_the_control_draws_the_ring() {
    for case in &CASES {
        let mut app = mount(case.render);
        let at = centre(&app, case.ringed);
        press(&mut app, at);
        assert_eq!(
            focused_and_ringed(&app, case),
            (true, false),
            "{}",
            case.name
        );
        for event_ in [
            PlatformEvent::KeyDown {
                key: KeyCode::Space,
                logical_key: Some(" ".into()),
                text: Some(" ".into()),
                modifiers: Modifiers::default(),
                repeat: KeyRepeat::Fresh,
            },
            PlatformEvent::KeyUp {
                key: KeyCode::Space,
                logical_key: Some(" ".into()),
                modifiers: Modifiers::default(),
            },
        ] {
            event(&mut app, event_);
        }
        assert_eq!(
            focused_and_ringed(&app, case),
            (true, true),
            "{}",
            case.name
        );
    }
}

/// #3751: the rings follow `Theme::focus_ring`. `Never` draws none after
/// Tab; `Always` draws them as `Auto` does (the theme's `Always` keys on
/// `:focus-visible` too).
#[test]
fn the_rings_follow_the_themes_focus_ring_mode() {
    use rinch_theme::{FocusRing, Theme};
    for (mode, ringed) in [
        (FocusRing::Never, false),
        (FocusRing::Auto, true),
        (FocusRing::Always, true),
    ] {
        for case in &CASES {
            let theme = Theme::builder().focus_ring(mode).build();
            let mut app = mount_themed(case.render, theme);
            tab(&mut app);
            assert_eq!(
                focused_and_ringed(&app, case),
                (true, ringed),
                "{} under {mode:?}",
                case.name
            );
        }
    }
}

/// #3751 for the Slider, whose ring is an outline on its thumb.
#[test]
fn the_slider_thumbs_ring_follows_the_themes_focus_ring_mode() {
    use rinch_components::Slider;
    use rinch_theme::{FocusRing, Theme};
    let render: Render = |s, _| Slider::default().render(s, &[]);
    for (mode, width) in [(FocusRing::Never, 0.0), (FocusRing::Auto, 2.0)] {
        let mut app = mount_themed(render, Theme::builder().focus_ring(mode).build());
        tab(&mut app);
        let slider = by_class(&app, "rinch-slider");
        let thumb = by_class(&app, "rinch-slider__thumb");
        let d = app.doc.as_ref().unwrap().borrow();
        assert!(d.tree.get(slider).unwrap().is_focus_visible, "{mode:?}");
        let style = &d.tree.get(thumb).unwrap().computed_style;
        assert_eq!(style.outline_width, width, "{mode:?}");
    }
}
