//! #2168: a `Popover` closes on a press outside it and the press still
//! reaches what it landed on (Chrome's `popover="auto"` light dismiss,
//! Mantine's `useClickOutside`); it moves the keyboard to an `autofocus`
//! child on open and gives it back on close without `trap_focus`; and its
//! flip and shift are options.
//!
//! Driven through the real event path under the real theme and component
//! stylesheets.

use super::perf_expect::*;
use super::*;
use rinch_components::{Popover, PopoverDropdown, PopoverTarget, Select, SelectOption};
use rinch_core::{Component, Signal};
use std::cell::Cell;

fn press(app: &mut RinchApp, (x, y): (f32, f32)) {
    let button = MouseButton::Left;
    app.handle_event(PlatformEvent::MouseDown { x, y, button }, SIZE, 1.0);
    app.handle_event(PlatformEvent::MouseUp { x, y, button }, SIZE, 1.0);
    settle(app);
}

fn centre(app: &RinchApp, selector: &str) -> (f32, f32) {
    let d = app.doc.as_ref().unwrap().borrow();
    let id = rinch_dom::testing::query_selector(&d.tree, selector)[0];
    let (x, y, w, h) = crate::app::hit_testing::painted_element_box(&d.tree, id as u64);
    (x + w / 2.0, y + h / 2.0)
}

fn node(app: &RinchApp, selector: &str) -> u64 {
    let d = app.doc.as_ref().unwrap().borrow();
    rinch_dom::testing::query_selector(&d.tree, selector)[0] as u64
}

fn focused(app: &RinchApp) -> Option<u64> {
    match app.focus_target {
        FocusTarget::Input(id) | FocusTarget::Node(id) => Some(id),
        _ => None,
    }
}

fn button(s: &mut RenderScope, id: &str) -> NodeHandle {
    let b = s.create_element("button");
    b.set_attribute("id", id);
    b.set_attribute("style", "display: block; width: 100px; height: 24px");
    b
}

/// What a fixture changes from a default `Popover`.
#[derive(Clone, Default)]
struct Opts {
    passthrough_off: bool,
    initial_focus: &'static str,
    return_focus_off: bool,
    /// An `autofocus` field inside the dropdown, after a plain one.
    autofocus_field: bool,
    /// A `Select` inside the dropdown.
    select: bool,
}

struct Page {
    app: RinchApp,
    open: Signal<bool>,
    /// How many times the outside button's click ran.
    outside_clicks: Rc<Cell<u32>>,
}

/// `#outside` beside a `Popover` whose `#trigger` toggles it, its dropdown
/// holding `#first` and, as asked, an `autofocus` `#auto` field and a
/// `Select`.
fn page(o: Opts) -> Page {
    let open = Signal::new(false);
    let outside_clicks = Rc::new(Cell::new(0));
    let clicks = outside_clicks.clone();
    let mut app = new_app(move |s: &mut RenderScope| {
        let wrap = s.create_element("div");
        wrap.set_attribute("style", "padding: 40px; display: flex; gap: 300px");
        let trigger = button(s, "trigger");
        let toggle = s.register_handler(move || open.update(|v| *v = !*v));
        trigger.set_attribute("data-rid", &toggle.0.to_string());
        let target = PopoverTarget.render(s, &[trigger]);
        let mut inside = vec![button(s, "first")];
        if o.autofocus_field {
            let field = s.create_element("input");
            field.set_attribute("id", "auto");
            field.set_attribute("autofocus", "");
            inside.push(field);
        }
        if o.select {
            let value = Signal::new("a".to_string());
            inside.push(
                Select {
                    data: vec![
                        SelectOption::new("a", "Any time"),
                        SelectOption::new("7d", "Past week"),
                    ],
                    value_fn: Some(Rc::new(move || value.get())),
                    ..Default::default()
                }
                .render(s, &[]),
            );
        }
        let dropdown = PopoverDropdown.render(s, &inside);
        let popover = Popover {
            opened_fn: Some(Rc::new(move || open.get())),
            onclose: Some(rinch_core::Callback::new(move || open.set(false))),
            position: "bottom-start".into(),
            width: "240px".into(),
            outside_press_passthrough: !o.passthrough_off,
            initial_focus: o.initial_focus.into(),
            return_focus: !o.return_focus_off,
            ..Default::default()
        }
        .render(s, &[target, dropdown]);
        wrap.append_child(&popover);
        let outside = button(s, "outside");
        let clicks = clicks.clone();
        let h = s.register_handler(move || clicks.set(clicks.get() + 1));
        outside.set_attribute("data-rid", &h.0.to_string());
        wrap.append_child(&outside);
        // A control that takes the click but not the keyboard.
        let nofocus = button(s, "nofocus");
        nofocus.set_attribute("data-nofocus", "");
        wrap.append_child(&nofocus);
        wrap
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    settle(&mut app);
    Page {
        app,
        open,
        outside_clicks,
    }
}

/// Open it the way a user does: a press on the trigger.
fn open_by_trigger(p: &mut Page) {
    let at = centre(&p.app, "#trigger");
    press(&mut p.app, at);
    assert!(p.open.get(), "the trigger opens it");
}

/// **Fails before #2168:** the outside press landed on the popover's
/// invisible backdrop, which closed it, and the button never heard it.
#[test]
fn an_outside_press_closes_the_popover_and_still_clicks_what_it_landed_on() {
    let mut p = page(Opts::default());
    open_by_trigger(&mut p);
    let at = centre(&p.app, "#outside");
    press(&mut p.app, at);
    assert!(!p.open.get(), "the outside press closes it");
    assert_eq!(
        p.outside_clicks.get(),
        1,
        "and the button under it is clicked"
    );
    assert!(
        rinch_dom::testing::query_selector(
            &p.app.doc.as_ref().unwrap().borrow().tree,
            ".rinch-popover__backdrop"
        )
        .is_empty(),
        "nothing covers the page"
    );
}

/// A press of any button outside dismisses, as a native popover's does: a
/// right or middle one too.
#[test]
fn a_press_of_any_button_outside_closes_it() {
    for button in [MouseButton::Right, MouseButton::Middle] {
        let mut p = page(Opts::default());
        open_by_trigger(&mut p);
        let (x, y) = centre(&p.app, "#outside");
        p.app
            .handle_event(PlatformEvent::MouseDown { x, y, button }, SIZE, 1.0);
        p.app
            .handle_event(PlatformEvent::MouseUp { x, y, button }, SIZE, 1.0);
        settle(&mut p.app);
        assert!(!p.open.get(), "{button:?}");
    }
}

/// The escape hatch: `outside_press_passthrough: false` keeps the backdrop,
/// which takes the press.
#[test]
fn without_passthrough_the_outside_press_only_closes_it() {
    let mut p = page(Opts {
        passthrough_off: true,
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    let at = centre(&p.app, "#outside");
    press(&mut p.app, at);
    assert!(!p.open.get());
    assert_eq!(p.outside_clicks.get(), 0, "the backdrop took the press");
}

/// A press inside the dropdown is not outside, and a press on the trigger is
/// the trigger's own: it toggles the popover shut once, not shut and open.
#[test]
fn a_press_inside_or_on_the_trigger_is_not_an_outside_press() {
    let mut p = page(Opts::default());
    open_by_trigger(&mut p);
    let at = centre(&p.app, "#first");
    press(&mut p.app, at);
    assert!(p.open.get(), "a press inside keeps it open");
    let at = centre(&p.app, "#trigger");
    press(&mut p.app, at);
    assert!(!p.open.get(), "the trigger toggles it shut");
}

/// A `Select` inside the dropdown is inside the popover: its list opens on
/// the first press, and a press on its backdrop closes the list alone.
#[test]
fn a_select_inside_the_dropdown_is_inside_the_popover() {
    let mut p = page(Opts {
        select: true,
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    let at = centre(&p.app, ".rinch-select__input");
    press(&mut p.app, at);
    let listed = |app: &RinchApp| {
        let d = app.doc.as_ref().unwrap().borrow();
        let id = rinch_dom::testing::query_selector(&d.tree, ".rinch-select__dropdown")[0];
        let (_, _, w, h) = crate::app::hit_testing::painted_element_box(&d.tree, id as u64);
        w > 0.0 && h > 0.0
    };
    assert!(listed(&p.app), "the list opens on the first press");
    assert!(p.open.get(), "and the popover stays open");
    // Far from both, on the Select's full-window backdrop.
    press(&mut p.app, (700.0, 560.0));
    assert!(!listed(&p.app), "the press closes the list");
    assert!(p.open.get(), "and not the popover around it");
    press(&mut p.app, (700.0, 560.0));
    assert!(!p.open.get(), "the next one closes the popover");
}

/// **Fails before #2168:** without `trap_focus` the popover never moved the
/// keyboard to its `autofocus` field, nor gave it back.
#[test]
fn an_autofocus_field_takes_the_keyboard_on_open_and_it_goes_back_on_close() {
    let mut p = page(Opts {
        autofocus_field: true,
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    let trigger = node(&p.app, "#trigger");
    assert_eq!(
        focused(&p.app),
        Some(node(&p.app, "#auto")),
        "autofocus wins"
    );
    p.app.handle_event(
        PlatformEvent::KeyDown {
            key: KeyCode::Escape,
            logical_key: None,
            text: None,
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Fresh,
        },
        SIZE,
        1.0,
    );
    settle(&mut p.app);
    assert!(!p.open.get(), "Escape closes it");
    assert_eq!(
        focused(&p.app),
        Some(trigger),
        "and the trigger has it back"
    );
}

/// Closed by a press elsewhere, the focus goes where the press puts it, not
/// back to the trigger: the restore runs before the press moves it.
#[test]
fn an_outside_press_leaves_the_focus_on_what_it_pressed() {
    let mut p = page(Opts {
        autofocus_field: true,
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    let at = centre(&p.app, "#outside");
    press(&mut p.app, at);
    assert!(!p.open.get());
    assert_eq!(focused(&p.app), Some(node(&p.app, "#outside")));

    // On the blank page: the press blurs, as a browser's does, after the
    // popover's close gave the focus back — not before, which would leave
    // the trigger focused by a press nowhere near it.
    let mut p = page(Opts {
        autofocus_field: true,
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    press(&mut p.app, (700.0, 560.0));
    assert!(!p.open.get());
    assert_eq!(focused(&p.app), None);
    // On a control that keeps the keyboard where it is (`data-nofocus`): the
    // close gave it back to the trigger, and there it stays — not left in the
    // closed dropdown.
    let mut p = page(Opts {
        autofocus_field: true,
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    let at = centre(&p.app, "#nofocus");
    press(&mut p.app, at);
    assert!(!p.open.get());
    assert_eq!(focused(&p.app), Some(node(&p.app, "#trigger")));
}

/// `initial_focus`: `"first"` goes to the dropdown's first focusable when
/// nothing has `autofocus` (not to the trigger, which is in the root too),
/// `"none"` stays put even with an `autofocus` field; and
/// `return_focus: false` leaves the keyboard where the close found it.
#[test]
fn initial_focus_and_return_focus_are_options() {
    // A dialog's rule: the first focusable, when nothing asks with
    // `autofocus` (the default would leave the keyboard on the trigger).
    let mut p = page(Opts {
        initial_focus: "first",
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    assert_eq!(focused(&p.app), Some(node(&p.app, "#first")));

    let mut p = page(Opts {
        initial_focus: "none",
        autofocus_field: true,
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    assert_eq!(focused(&p.app), Some(node(&p.app, "#trigger")));

    let mut p = page(Opts {
        autofocus_field: true,
        return_focus_off: true,
        ..Opts::default()
    });
    open_by_trigger(&mut p);
    let auto = node(&p.app, "#auto");
    assert_eq!(focused(&p.app), Some(auto));
    p.open.set(false);
    settle(&mut p.app);
    assert_ne!(
        focused(&p.app),
        Some(node(&p.app, "#trigger")),
        "no restore to the trigger"
    );
}

/// The placement knobs a fixture turns.
#[derive(Clone, Copy)]
struct Place {
    wrap: &'static str,
    position: &'static str,
    width: &'static str,
    flip: bool,
    shift: bool,
    padding: Option<f32>,
}

/// A painted `(x, y, w, h)` box.
type Box4 = (f32, f32, f32, f32);

/// The painted boxes of the open dropdown and of its trigger for a Popover
/// placed as `p` says, its dropdown 200px tall.
fn placed(p: Place) -> (Box4, Box4) {
    let open = Signal::new(true);
    let mut app = new_app(move |s: &mut RenderScope| {
        let wrap = s.create_element("div");
        wrap.set_attribute("style", p.wrap);
        let trigger = button(s, "trigger");
        let target = PopoverTarget.render(s, &[trigger]);
        let body = s.create_element("div");
        body.set_attribute("style", "height: 200px");
        let dropdown = PopoverDropdown.render(s, &[body]);
        let popover = Popover {
            opened_fn: Some(Rc::new(move || open.get())),
            position: p.position.into(),
            width: p.width.into(),
            flip: p.flip,
            shift: p.shift,
            collision_padding: p.padding,
            ..Default::default()
        }
        .render(s, &[target, dropdown]);
        wrap.append_child(&popover);
        wrap
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    settle(&mut app);
    settle(&mut app);
    let d = app.doc.as_ref().unwrap().borrow();
    let tree = &d.tree;
    let dd = rinch_dom::testing::query_selector(tree, ".rinch-popover__dropdown")[0];
    let tr = rinch_dom::testing::query_selector(tree, "#trigger")[0];
    (
        crate::app::hit_testing::painted_element_box(tree, dd as u64),
        crate::app::hit_testing::painted_element_box(tree, tr as u64),
    )
}

const BOTTOM_EDGE: Place = Place {
    wrap: "padding-top: 540px; padding-left: 40px",
    position: "bottom",
    width: "",
    flip: true,
    shift: true,
    padding: None,
};

/// `flip: false` keeps a bottom dropdown below a trigger at the window's
/// bottom edge, where the default flips it above.
#[test]
fn flip_is_an_option() {
    for flip in [true, false] {
        let ((_, dy, _, _), (_, ty, _, _)) = placed(Place {
            flip,
            ..BOTTOM_EDGE
        });
        assert_eq!(
            dy > ty,
            !flip,
            "flip: {flip} — below the trigger only without flip"
        );
    }
}

/// A 300px dropdown starting at a trigger near the right edge: shifted in to
/// `collision_padding` (8px by default) from the edge, or, with
/// `shift: false`, left running past it.
#[test]
fn shift_and_collision_padding_are_options() {
    let vw = SIZE.0 as f32;
    let right = |p: Place| {
        let ((x, _, w, _), _) = placed(p);
        x + w
    };
    let base = Place {
        wrap: "padding-top: 40px; padding-left: 700px",
        position: "bottom-start",
        width: "300px",
        ..BOTTOM_EDGE
    };
    assert!(
        right(Place {
            shift: false,
            ..base
        }) > vw,
        "positive control: unshifted, it runs past the edge"
    );
    assert!((right(base) - (vw - 8.0)).abs() < 0.5, "{}", right(base));
    let padded = right(Place {
        padding: Some(30.0),
        ..base
    });
    assert!((padded - (vw - 30.0)).abs() < 0.5, "{padded}");
}
