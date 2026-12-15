//! Issue #3457: the press that closes an open desktop `<select>` popup goes on
//! to the page, as Chrome delivers it.
//!
//! Chrome (`WebFrameWidgetImpl::HandleMouseDown`) cancels the page popup,
//! delivers the press to the page, and cancels the popup again if the press
//! re-opened the same one. Measured in Chrome 159 (Playwright): a press on a
//! button outside an open select focuses that button and fires its click; a
//! press on the select's `<label>` focuses the select. rinch used to close the
//! popup and swallow the press, so none of that happened.
//!
//! Driven through `handle_event` with real `MouseDown`/`MouseUp` pairs.

use super::*;
use std::cell::Cell;

const VIEWPORT: (f32, f32) = (800.0, 600.0);

struct Fixture {
    app: RinchApp,
    select: u64,
    button: u64,
    label: u64,
    /// How many times the button's click handler ran.
    clicks: Rc<Cell<u32>>,
}

/// A row: a 200x30 `<select id="s">`, a button, and a `<label for="s">`, all
/// on the line the select sits on, so the select's list (which opens below
/// it) covers none of them.
fn mount() -> Fixture {
    let ids: Rc<Cell<(u64, u64, u64)>> = Rc::new(Cell::new((0, 0, 0)));
    let ids_in = ids.clone();
    let clicks = Rc::new(Cell::new(0u32));
    let clicks_in = clicks.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute(
            "style",
            "padding: 20px; display: flex; gap: 20px; align-items: flex-start; \
             line-height: 20px; font-size: 16px; height: 400px",
        );
        let select = scope.create_element("select");
        select.set_attribute("id", "s");
        select.set_attribute("style", "width: 200px; height: 30px");
        for label in ["one", "two", "three"] {
            let opt = scope.create_element("option");
            opt.set_attribute("value", label);
            let t = scope.create_text(label);
            opt.append_child(&t);
            select.append_child(&opt);
        }
        root.append_child(&select);

        let button = scope.create_element("button");
        button.set_attribute("style", "width: 100px; height: 30px");
        let clicks_in = clicks_in.clone();
        let hid = scope.register_handler(move || clicks_in.set(clicks_in.get() + 1));
        button.set_attribute("data-rid", &hid.0.to_string());
        let t = scope.create_text("Go");
        button.append_child(&t);
        root.append_child(&button);

        let label = scope.create_element("label");
        label.set_attribute("for", "s");
        label.set_attribute("style", "display: block; width: 100px; height: 30px");
        let t = scope.create_text("Pick");
        label.append_child(&t);
        root.append_child(&label);

        ids_in.set((select.node_id().0, button.node_id().0, label.node_id().0));
        root
    });
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    let (select, button, label) = ids.get();
    Fixture {
        app,
        select,
        button,
        label,
        clicks,
    }
}

fn press(app: &mut RinchApp, (x, y): (f32, f32), button: MouseButton) {
    app.handle_event(PlatformEvent::MouseDown { x, y, button }, (800, 600), 1.0);
    app.handle_event(PlatformEvent::MouseUp { x, y, button }, (800, 600), 1.0);
}

fn centre(app: &RinchApp, node_id: u64) -> (f32, f32) {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let (x, y, w, h) = painted_element_box(&d.tree, node_id);
    assert!(w > 0.0 && h > 0.0, "node {node_id} has no box to aim at");
    (x + w / 2.0, y + h / 2.0)
}

/// What holds the keyboard and the DOM `:focus`.
fn focus_of(app: &RinchApp) -> (FocusTarget, Option<u64>) {
    let focused = app
        .doc
        .as_ref()
        .and_then(|doc| doc.borrow().tree.interaction.focused_node);
    (app.focus_target, focused)
}

/// Open the list with a primary press, as a user would.
fn open(f: &mut Fixture) {
    let at = centre(&f.app, f.select);
    press(&mut f.app, at, MouseButton::Left);
    assert!(f.app.is_select_open(), "precondition: the list is open");
    assert_eq!(f.app.focus_target, FocusTarget::Select(f.select));
}

/// The positive control for the press below: with no list open, the same
/// press on the button focuses it and clicks it once.
#[test]
fn a_press_on_the_button_focuses_and_clicks_it() {
    let mut f = mount();
    let at = centre(&f.app, f.button);
    press(&mut f.app, at, MouseButton::Left);
    assert_eq!(f.clicks.get(), 1);
    assert_eq!(
        focus_of(&f.app),
        (FocusTarget::Node(f.button), Some(f.button))
    );
}

/// The dismissing press reaches the button: it closes the list, focuses the
/// button and fires its click, as in Chrome.
#[test]
fn the_press_that_closes_the_list_clicks_the_button_under_it_3457() {
    let mut f = mount();
    open(&mut f);
    let at = centre(&f.app, f.button);
    press(&mut f.app, at, MouseButton::Left);
    assert!(!f.app.is_select_open(), "the press closes the list");
    assert_eq!(f.clicks.get(), 1, "and clicks the button under it");
    assert_eq!(
        focus_of(&f.app),
        (FocusTarget::Node(f.button), Some(f.button)),
        "and focuses the button"
    );
}

/// A right or middle dismissing press focuses the button too (a browser's
/// mousedown focuses whatever the button, #452) and clicks nothing, exactly
/// as the same press does with no list open.
#[test]
fn a_secondary_press_that_closes_the_list_focuses_the_button_3457() {
    for button in [MouseButton::Right, MouseButton::Middle] {
        let mut f = mount();
        open(&mut f);
        let at = centre(&f.app, f.button);
        press(&mut f.app, at, button);
        assert!(!f.app.is_select_open(), "{button:?} press closes the list");
        assert_eq!(f.clicks.get(), 0, "{button:?} press is no click");
        assert_eq!(
            focus_of(&f.app),
            (FocusTarget::Node(f.button), Some(f.button)),
            "{button:?} press focuses the button"
        );
    }
}

/// A dismissing press on the select's `<label>` focuses the select through
/// the label, as in Chrome, and does not open the list again.
#[test]
fn the_press_that_closes_the_list_on_its_label_focuses_the_select_3457() {
    let mut f = mount();
    open(&mut f);
    let at = centre(&f.app, f.label);
    press(&mut f.app, at, MouseButton::Left);
    assert!(!f.app.is_select_open(), "the press closes the list");
    assert_eq!(
        focus_of(&f.app),
        (FocusTarget::Node(f.select), Some(f.select)),
        "the label hands the focus to the select"
    );
}

/// A press on the select itself closes its list and does not open it again
/// (Chrome cancels the popup the press re-opened); the next press on it opens
/// it, so the refusal lasts for that one press only.
#[test]
fn only_the_dismissing_press_is_kept_from_reopening_the_list_3457() {
    let mut f = mount();
    open(&mut f);
    let at = centre(&f.app, f.select);
    press(&mut f.app, at, MouseButton::Left);
    assert!(!f.app.is_select_open(), "the press on the select closes it");
    assert_eq!(
        focus_of(&f.app),
        (FocusTarget::Node(f.select), Some(f.select))
    );
    press(&mut f.app, at, MouseButton::Left);
    assert!(f.app.is_select_open(), "the next press opens it again");
}

// ── The list's own scrollbar ─────────────────────────────────────────────────

/// A `<select>` with 40 options, whose open list scrolls, and how many times
/// its `oninput` ran.
fn mount_long() -> (RinchApp, u64, Rc<Cell<u32>>) {
    let sel: Rc<Cell<u64>> = Rc::new(Cell::new(0));
    let sel_in = sel.clone();
    let picks = Rc::new(Cell::new(0u32));
    let picks_in = picks.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "padding: 20px; font-size: 16px; line-height: 20px");
        let select = scope.create_element("select");
        select.set_attribute("style", "width: 200px; height: 30px");
        for i in 0..40 {
            let opt = scope.create_element("option");
            opt.set_attribute("value", &i.to_string());
            let t = scope.create_text(&format!("option {i}"));
            opt.append_child(&t);
            select.append_child(&opt);
        }
        let picks_in = picks_in.clone();
        let hid = scope.register_input_handler(move |_| picks_in.set(picks_in.get() + 1));
        select.set_attribute("data-oninput", &hid.0.to_string());
        sel_in.set(select.node_id().0);
        root.append_child(&select);
        root
    });
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    (app, sel.get(), picks)
}

fn scroll_top(app: &RinchApp, id: u64) -> f64 {
    app.doc.as_ref().unwrap().borrow().tree.nodes[id]
        .scroll_offset
        .1
}

/// A primary press on the open list's scrollbar is the bar's: a press on the
/// track jumps the list, and a drag on the thumb scrolls it. Neither picks
/// the option under the bar or closes the list, and the list keeps the
/// keyboard. The press handling that took every press in the list first
/// (#3457) must let this one through to the scrollbar branch.
#[test]
fn a_press_on_the_open_lists_scrollbar_scrolls_it() {
    for drag in [false, true] {
        let (mut app, select, picks) = mount_long();
        let at = centre(&app, select);
        press(&mut app, at, MouseButton::Left);
        assert!(app.is_select_open(), "precondition: the list is open");
        let panel = app.open_select.as_ref().unwrap().panel_id;
        let (px, py, pw, ph) = {
            let d = app.doc.as_ref().unwrap().borrow();
            painted_element_box(&d.tree, panel)
        };
        let bar_x = px + pw - 3.0;
        {
            let d = app.doc.as_ref().unwrap().borrow();
            let hit = super::hit_testing::find_scrollbar_hit(&d.tree, bar_x, py + ph / 2.0)
                .expect("precondition: the list has a bar to press");
            assert_eq!(hit.node_id, panel);
        }
        assert_eq!(scroll_top(&app, panel), 0.0, "precondition: at the top");
        let focus_before = focus_of(&app);

        if drag {
            // The thumb starts at the top of the track.
            let from = (bar_x, py + 12.0);
            let to = (bar_x, py + ph / 2.0);
            let ev = |app: &mut RinchApp, e| app.handle_event(e, (800, 600), 1.0);
            ev(
                &mut app,
                PlatformEvent::MouseDown {
                    x: from.0,
                    y: from.1,
                    button: MouseButton::Left,
                },
            );
            ev(&mut app, PlatformEvent::MouseMove { x: to.0, y: to.1 });
            ev(
                &mut app,
                PlatformEvent::MouseUp {
                    x: to.0,
                    y: to.1,
                    button: MouseButton::Left,
                },
            );
        } else {
            press(&mut app, (bar_x, py + ph - 8.0), MouseButton::Left);
        }

        assert!(
            scroll_top(&app, panel) > 0.0,
            "drag={drag}: the list scrolled"
        );
        assert!(app.is_select_open(), "drag={drag}: the list stays open");
        assert_eq!(picks.get(), 0, "drag={drag}: nothing is picked");
        assert_eq!(app.focus_target, FocusTarget::Select(select));
        assert_eq!(
            focus_of(&app),
            focus_before,
            "drag={drag}: no `:focus` moves into the list"
        );
    }
}
