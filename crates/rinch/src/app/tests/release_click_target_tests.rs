//! What a click that waits for the release clicks (`click_target.rs`): a press
//! on a link in selectable text, and one on a draggable, when the page changes
//! or the pointer moves between the press and the release.
//!
//! Each row is Chrome 158's own answer, measured with real mouse, pen and
//! touch input on the same tree: a mouse or a pen clicks the nearest common
//! ancestor of what it pressed and what it released on, and nothing once the
//! pressed element left its parent; a finger clicks what is under it as it
//! lifts.

use super::*;
use crate::render_surface::{SurfacePointer, SurfacePointerKind, set_current_pointer};
use std::cell::RefCell;

const VP: (u32, u32) = (800, 600);

type Log = Rc<RefCell<Vec<&'static str>>>;

/// ```text
/// card (300x160, clickable)
///   btn (200x40, clickable)
///     link (<a href>)
///       one (100x40)  two (100x40)
/// ```
#[derive(Clone)]
struct Card {
    card: NodeHandle,
    btn: NodeHandle,
    link: NodeHandle,
    one: NodeHandle,
    two: NodeHandle,
    text: NodeHandle,
    /// Stands in for `one` where a test replaces it.
    fresh: NodeHandle,
}

fn mount(draggable: bool) -> (RinchApp, Card, Log) {
    let log: Log = Rc::default();
    let card: Rc<RefCell<Option<Card>>> = Rc::default();
    let (log_in, out) = (log.clone(), card.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let on = |scope: &mut RenderScope, node: &NodeHandle, name: &'static str| {
            let log = log_in.clone();
            let id = scope.register_handler(move || log.borrow_mut().push(name));
            node.set_attribute("data-rid", &id.0.to_string());
        };
        let card = scope.create_element("div");
        let select = if draggable { "" } else { "user-select: text;" };
        card.set_attribute(
            "style",
            &format!("{select} width: 300px; height: 160px; font: 16px/20px sans-serif"),
        );
        if draggable {
            card.set_attribute("draggable", "true");
        }
        on(scope, &card, "card");
        let btn = scope.create_element("button");
        btn.set_attribute(
            "style",
            &format!("{select} display: block; width: 200px; height: 40px; padding: 0; border: 0"),
        );
        on(scope, &btn, "btn");
        let link = scope.create_element("a");
        link.set_attribute("href", "https://shop.example/");
        link.set_attribute("style", "display: flex; width: 200px; height: 40px");
        let label = |scope: &mut RenderScope, words: &str| {
            let span = scope.create_element("span");
            span.set_attribute("style", "display: block; width: 100px; height: 40px");
            let text = scope.create_text(words);
            span.append_child(&text);
            (span, text)
        };
        let (one, text) = label(scope, "one");
        let (two, _) = label(scope, "two");
        let (fresh, _) = label(scope, "new");
        link.append_child(&one);
        link.append_child(&two);
        btn.append_child(&link);
        card.append_child(&btn);
        *out.borrow_mut() = Some(Card {
            card: card.clone(),
            btn,
            link,
            one,
            two,
            text,
            fresh,
        });
        card
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let card = card.borrow_mut().take().unwrap();
    (app, card, log)
}

fn send(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
}

fn press(app: &mut RinchApp, (x, y): (f32, f32)) {
    let button = MouseButton::Left;
    send(app, PlatformEvent::MouseDown { x, y, button });
}

fn release(app: &mut RinchApp, (x, y): (f32, f32)) {
    let button = MouseButton::Left;
    send(app, PlatformEvent::MouseUp { x, y, button });
}

/// `(x, y)` from the card's corner, in the window.
fn from_card(app: &RinchApp, card: &Card, (x, y): (f32, f32)) -> (f32, f32) {
    let d = app.doc.as_ref().unwrap().borrow();
    let (cx, cy, _, _) = painted_element_box(&d.tree, card.card.node_id().0);
    (cx + x, cy + y)
}

/// The click of one press, `change` and release (points from the card's
/// corner), with a pointer of `kind`.
fn click(
    draggable: bool,
    kind: SurfacePointerKind,
    (down, up): ((f32, f32), (f32, f32)),
    change: &dyn Fn(&Card),
) -> Option<&'static str> {
    struct Unnamed;
    impl Drop for Unnamed {
        fn drop(&mut self) {
            set_current_pointer(None);
        }
    }
    let _unnamed = Unnamed;
    let (mut app, card, log) = mount(draggable);
    let (down, up) = (from_card(&app, &card, down), from_card(&app, &card, up));
    set_current_pointer(Some(SurfacePointer {
        id: 7,
        kind,
        ..SurfacePointer::mouse(true)
    }));
    press(&mut app, down);
    assert!(log.borrow().is_empty(), "the click waits for the release");
    change(&card);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    release(&mut app, up);
    let log = log.borrow();
    assert!(log.len() <= 1, "one click at most: {log:?}");
    log.first().copied()
}

/// Every row, in selectable text and in a draggable, with a mouse, a pen and a
/// finger.
#[test]
fn a_click_at_the_release_is_for_the_element_chrome_clicks() {
    const ON: (f32, f32) = (10.0, 10.0);
    const STILL: ((f32, f32), (f32, f32)) = (ON, ON);
    type Row<'a> = (
        &'a str,
        ((f32, f32), (f32, f32)),
        &'a dyn Fn(&Card),
        Option<&'a str>,
        Option<&'a str>,
    );
    let disable = |c: &Card| c.btn.set_attribute("disabled", "");
    let relabel = |c: &Card| c.one.replace_with(&c.fresh);
    let rows: &[Row] = &[
        ("nothing", STILL, &|_| {}, Some("btn"), Some("btn")),
        (
            "text written",
            STILL,
            &|c| c.text.set_text("1"),
            Some("btn"),
            Some("btn"),
        ),
        (
            "text replaced",
            STILL,
            &|c| c.one.set_text("1"),
            Some("btn"),
            Some("btn"),
        ),
        ("label replaced", STILL, &relabel, None, Some("btn")),
        ("disabled", STILL, &disable, None, None),
        (
            "disabled, label replaced",
            STILL,
            &|c| {
                disable(c);
                relabel(c)
            },
            None,
            None,
        ),
        (
            "button removed",
            STILL,
            &|c| c.btn.remove(),
            None,
            Some("card"),
        ),
        (
            "taken out and put back",
            STILL,
            &|c| {
                c.one.remove();
                c.link.insert_before(&c.one, &c.two)
            },
            None,
            Some("btn"),
        ),
        (
            "moved",
            STILL,
            &|c| c.link.append_child(&c.one),
            None,
            Some("btn"),
        ),
        (
            "onto the other label",
            ((98.0, 10.0), (102.0, 10.0)),
            &|_| {},
            Some("btn"),
            Some("btn"),
        ),
        (
            "off the button",
            ((10.0, 38.0), (10.0, 44.0)),
            &|_| {},
            Some("card"),
            Some("card"),
        ),
        (
            "off the button, disabled",
            ((10.0, 38.0), (10.0, 44.0)),
            &disable,
            Some("card"),
            Some("card"),
        ),
        ("far off", (ON, (10.0, 120.0)), &|_| {}, Some("card"), None),
    ];
    let mut wrong = Vec::new();
    for draggable in [false, true] {
        for (name, points, change, mouse, touch) in rows {
            for (kind, want) in [
                (SurfacePointerKind::Mouse, mouse),
                (SurfacePointerKind::Pen, mouse),
                (SurfacePointerKind::Touch, touch),
            ] {
                let got = click(draggable, kind, *points, change);
                if got != *want {
                    wrong.push(format!(
                        "{name}, {kind:?}, draggable {draggable}: {got:?}, Chrome {want:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The press's own `onmousedown` replaces the label: Chrome has noted the
/// pressed element by then, so nothing is clicked. In a draggable; elsewhere
/// the replacement can be hit by the press itself, which then clicks at once.
#[test]
fn a_label_replaced_by_the_presss_own_handler_clicks_nothing() {
    let (mut app, card, log) = mount(true);
    let c = card.clone();
    let id = rinch_core::events::register_handler(Rc::new(move || {
        c.one.replace_with(&c.fresh);
    }));
    card.card.set_attribute("data-onmousedown", &id.to_string());
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let p = from_card(&app, &card, (10.0, 10.0));
    press(&mut app, p);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    release(&mut app, p);
    assert!(log.borrow().is_empty(), "{log:?}");
}

/// A cancelled press clicks nothing, even if a release comes after it.
#[test]
fn a_cancel_drops_the_click() {
    for draggable in [false, true] {
        let (mut app, card, log) = mount(draggable);
        let p = from_card(&app, &card, (10.0, 10.0));
        press(&mut app, p);
        send(&mut app, PlatformEvent::PointerCancel);
        release(&mut app, p);
        assert!(log.borrow().is_empty(), "draggable {draggable}: {log:?}");
        // Positive control: the next click is one. (A selection's click count
        // would make it a double click, which follows nothing.)
        app.click_count = 0;
        app.last_click_pos = (-100.0, -100.0);
        press(&mut app, p);
        release(&mut app, p);
        assert_eq!(*log.borrow(), ["btn"], "draggable {draggable}");
    }
}

/// A draggable tab in a `data-drag-window` titlebar, pressed near its edge and
/// released on the bare titlebar: the click is for what holds both, and the
/// window is not asked to move, since no button is held. A press on the
/// titlebar still moves it.
#[test]
fn a_release_on_a_titlebar_does_not_drag_the_window() {
    let (mut app, card, log) = mount(true);
    // `btn` is the titlebar and `one` the tab.
    card.card.remove_attribute("draggable");
    card.btn.remove_attribute("data-rid");
    card.btn.set_attribute("data-drag-window", "");
    card.one.set_attribute("draggable", "true");
    let tab = log.clone();
    let id = rinch_core::events::register_handler(Rc::new(move || tab.borrow_mut().push("tab")));
    card.one.set_attribute("data-rid", &id.to_string());
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);

    let mut step = |x: f32, down: bool| {
        let (x, y) = from_card(&app, &card, (x, 10.0));
        let button = MouseButton::Left;
        let event = if down {
            PlatformEvent::MouseDown { x, y, button }
        } else {
            PlatformEvent::MouseUp { x, y, button }
        };
        let actions = app.handle_event(event, VP, 1.0);
        let drags = actions.iter().any(|a| matches!(a, AppAction::DragWindow));
        (drags, std::mem::take(&mut *log.borrow_mut()))
    };
    // On the tab, then from the tab onto the titlebar beside it.
    for (up, clicked) in [(98.0, "tab"), (102.0, "card")] {
        assert_eq!(step(98.0, true), (false, vec![]), "press, up at {up}");
        assert_eq!(step(up, false), (false, vec![clicked]), "up at {up}");
    }
    assert_eq!(step(150.0, true), (true, vec![]), "a press on the titlebar");
    assert_eq!(step(150.0, false), (false, vec![]), "its release");
}

/// A field that takes the pressed label's place in a draggable was not
/// pressed, so the release does not focus it.
#[test]
fn a_release_does_not_focus_a_field_that_was_not_pressed() {
    for replaced in [true, false] {
        let (mut app, card, _) = mount(true);
        let field = |node: &NodeHandle| node.set_attribute("data-oninput", "1");
        if !replaced {
            field(&card.one);
        }
        app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
        let p = from_card(&app, &card, (10.0, 10.0));
        press(&mut app, p);
        if replaced {
            field(&card.fresh);
            card.one.replace_with(&card.fresh);
        }
        app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
        release(&mut app, p);
        let focused = matches!(app.focus_target, FocusTarget::Input(_));
        assert_eq!(focused, !replaced, "replaced: {replaced}");
    }
}

/// The app may turn a pressed label into a field and focus it, from
/// `onmousedown` or from a hold timer: the release leaves it the keyboard. A
/// press nothing answered blurs a field focused elsewhere, as on any press.
#[test]
fn a_release_does_not_blur_a_field_focused_during_the_press() {
    for how in ["onmousedown", "timer", "untouched"] {
        let (mut app, card, _) = mount(true);
        let field = card.fresh.clone();
        field.set_attribute("data-oninput", "1");
        if how == "untouched" {
            card.link.append_child(&field);
        }
        let swap = {
            let (label, field) = (card.one.clone(), field.clone());
            move || {
                label.replace_with(&field);
                field.focus();
            }
        };
        if how == "onmousedown" {
            let id = rinch_core::events::register_handler(Rc::new(swap.clone()));
            card.card.set_attribute("data-onmousedown", &id.to_string());
        }
        app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
        let p = from_card(&app, &card, (10.0, 10.0));
        if how == "untouched" {
            field.focus();
            send(&mut app, PlatformEvent::AboutToWait);
        } else {
            press(&mut app, p);
        }
        if how == "timer" {
            swap();
        }
        send(&mut app, PlatformEvent::AboutToWait);
        app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
        let on_field = FocusTarget::Input(field.node_id().0);
        assert_eq!(app.focus_target, on_field, "precondition: {how}");
        if how == "untouched" {
            press(&mut app, p);
        }
        release(&mut app, p);
        assert_eq!(app.focus_target == on_field, how != "untouched", "{how}");
    }
}
