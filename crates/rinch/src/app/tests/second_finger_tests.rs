//! A second finger beside the one whose press holds a gesture of the document
//! (`app/press_pointer.rs`): its moves, its lift and its cancel neither drive,
//! complete nor end that gesture, which is its own finger's to finish. There
//! is still one gesture at a time, so a second finger's *press* ends the first
//! one's and takes over.
//!
//! Events name their pointer as the desktop shell does
//! (`set_current_pointer`), and each touch reports a move where it lands or
//! lifts first. [`A`] is the finger with the gesture, [`B`] the other one.

use super::missed_release_381_tests as drag_page;
use super::missed_release_1028_tests::{
    EMPTY, OVER_TARGET, SOURCE, focus_offset, mount_dnd, mount_scroller, mount_text, scroll_top,
    send,
};
use super::*;
use crate::render_surface::{
    SurfacePointer, SurfacePointerKind, create_render_surface, set_current_pointer,
};
use rinch_core::Component;
use std::cell::Cell;

const A: u64 = 10;
const B: u64 = 11;

type At = (f32, f32);

fn finger(id: u64) -> SurfacePointer {
    SurfacePointer {
        id,
        kind: SurfacePointerKind::Touch,
        pressure: 0.5,
        primary: id == A,
    }
}

/// `event`, from `pointer`.
fn from(app: &mut RinchApp, pointer: SurfacePointer, event: PlatformEvent) {
    set_current_pointer(Some(pointer));
    send(app, event);
    set_current_pointer(None);
}

fn moved(app: &mut RinchApp, id: u64, (x, y): At) {
    from(app, finger(id), PlatformEvent::MouseMove { x, y });
}

fn down(app: &mut RinchApp, id: u64, (x, y): At) {
    moved(app, id, (x, y));
    let button = MouseButton::Left;
    from(app, finger(id), PlatformEvent::MouseDown { x, y, button });
}

fn lift(app: &mut RinchApp, id: u64, (x, y): At) {
    moved(app, id, (x, y));
    let button = MouseButton::Left;
    from(app, finger(id), PlatformEvent::MouseUp { x, y, button });
}

fn cancel(app: &mut RinchApp, id: u64) {
    from(app, finger(id), PlatformEvent::PointerCancel);
}

/// How the second finger's touch ends.
#[derive(Clone, Copy, Debug)]
enum Ending {
    Lift,
    Cancel,
}

const ENDINGS: [Ending; 2] = [Ending::Lift, Ending::Cancel];

/// Finger `id` moves about, then its touch ends at `at`.
fn wander_and_end(app: &mut RinchApp, id: u64, at: At, ending: Ending) {
    moved(app, id, (at.0 - 31.0, at.1 - 23.0));
    moved(app, id, at);
    match ending {
        Ending::Lift => lift(app, id, at),
        Ending::Cancel => cancel(app, id),
    }
}

// ── The second finger was down first ───────────────────────────────────────

#[test]
fn a_drag_is_its_own_fingers_to_move_and_to_end() {
    for ending in ENDINGS {
        let (mut app, log) = drag_page::mount();
        down(&mut app, B, drag_page::ELSEWHERE);
        down(&mut app, A, drag_page::ARM);
        moved(&mut app, A, drag_page::LAST_MOVE);
        wander_and_end(&mut app, B, (511.0, 402.0), ending);
        assert_eq!(*log.moves.borrow(), [drag_page::LAST_MOVE], "{ending:?}");
        assert!(log.ends.borrow().is_empty(), "{ending:?} committed it");
        assert!(log.cancels.borrow().is_empty(), "{ending:?} cancelled it");

        moved(&mut app, A, (217.0, 133.0));
        assert_eq!(log.moves.borrow().last(), Some(&(217.0, 133.0)));
        lift(&mut app, A, (219.0, 135.0));
        assert_eq!(*log.ends.borrow(), [(219.0, 135.0)], "{ending:?}");
        assert!(log.cancels.borrow().is_empty());
    }
}

/// The finger that armed it is still the one a cancel ends it for.
#[test]
fn a_drag_ends_with_its_own_fingers_cancel() {
    let (mut app, log) = drag_page::mount();
    down(&mut app, B, drag_page::ELSEWHERE);
    down(&mut app, A, drag_page::ARM);
    moved(&mut app, A, drag_page::LAST_MOVE);
    cancel(&mut app, A);
    assert_eq!(*log.cancels.borrow(), [drag_page::LAST_MOVE]);
    lift(&mut app, B, drag_page::ELSEWHERE);
    assert!(log.ends.borrow().is_empty());
}

#[test]
fn an_element_drag_is_dropped_by_its_own_finger() {
    for ending in ENDINGS {
        let (mut app, log) = mount_dnd();
        down(&mut app, B, EMPTY);
        down(&mut app, A, SOURCE);
        moved(&mut app, A, (93.0, 71.0));
        moved(&mut app, A, OVER_TARGET);
        wander_and_end(&mut app, B, (302.0, 411.0), ending);
        let drag = app.active_dnd.as_ref().expect("still dragging");
        assert_eq!(drag.cursor, OVER_TARGET, "{ending:?}: the drag's own place");
        assert_eq!(
            (log.drops.get(), log.leaves.get(), log.ends.get()),
            (0, 0, 0)
        );

        lift(&mut app, A, OVER_TARGET);
        assert_eq!((log.drops.get(), log.ends.get()), (1, 1), "{ending:?}");
    }
}

/// Before the threshold: the other finger's travel starts no drag, and its
/// end clicks nothing.
#[test]
fn a_press_on_a_draggable_is_clicked_by_its_own_release() {
    for ending in ENDINGS {
        let (mut app, log) = mount_dnd();
        down(&mut app, B, EMPTY);
        down(&mut app, A, SOURCE);
        wander_and_end(&mut app, B, (302.0, 411.0), ending);
        assert!(app.pending_drag.is_some(), "{ending:?}: still pending");
        assert_eq!(log.source_clicks.get(), 0, "{ending:?} clicked it");

        lift(&mut app, A, SOURCE);
        assert_eq!((log.source_clicks.get(), log.ends.get()), (1, 0));
    }
}

#[test]
fn a_scrollbar_drag_follows_its_own_finger() {
    for ending in ENDINGS {
        let (mut app, id) = mount_scroller();
        down(&mut app, B, EMPTY);
        down(&mut app, A, (195.0, 213.0));
        moved(&mut app, A, (195.0, 247.0));
        let at = scroll_top(&app, id);
        assert!(at > 0.0, "precondition: the drag scrolls");
        wander_and_end(&mut app, B, (611.0, 391.0), ending);
        assert_eq!(scroll_top(&app, id), at, "{ending:?}");

        moved(&mut app, A, (195.0, 263.0));
        assert!(scroll_top(&app, id) > at, "{ending:?}: still A's to drag");
        lift(&mut app, A, (195.0, 263.0));
        assert!(app.scrollbar_drag.is_none());
    }
}

#[test]
fn a_text_selection_follows_its_own_finger() {
    for ending in ENDINGS {
        let mut app = mount_text();
        down(&mut app, B, EMPTY);
        down(&mut app, A, (23.0, 9.0));
        moved(&mut app, A, (187.0, 11.0));
        let focus = focus_offset(&app);
        wander_and_end(&mut app, B, (371.0, 13.0), ending);
        assert_eq!(focus_offset(&app), focus, "{ending:?}");

        moved(&mut app, A, (283.0, 11.0));
        assert!(focus_offset(&app) > focus, "{ending:?}: still selecting");
        lift(&mut app, A, (283.0, 11.0));
        assert!(!app.text_selecting);
    }
}

/// An editor's drag-select, whose state is the editor registry's.
#[test]
fn an_editor_drag_select_ends_with_its_own_finger() {
    for ending in ENDINGS {
        let (mut app, _log) = drag_page::mount();
        let doc = rinch_core::doc_identity(app.doc_key());
        down(&mut app, B, drag_page::ELSEWHERE);
        down(&mut app, A, (411.0, 307.0));
        crate::editor::begin_drag(doc, 987_654, 3);
        wander_and_end(&mut app, B, (511.0, 402.0), ending);
        assert!(crate::editor::drag_anchor(doc).is_some(), "{ending:?}");
        lift(&mut app, A, (411.0, 307.0));
        assert!(crate::editor::drag_anchor(doc).is_none());
    }
}

/// `<input>`s: a range's thumb, and a text field whose autoscroll goes to
/// where the selecting finger is, not to where any pointer moved last.
fn mount_input(attrs: &'static [(&'static str, &'static str)]) -> (RinchApp, u64) {
    let id: Rc<Cell<u64>> = Rc::default();
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px");
        let input = scope.create_element("input");
        input.set_attribute(
            "style",
            "position: absolute; left: 50px; top: 50px; width: 200px; height: 20px; margin: 0",
        );
        for (name, value) in attrs {
            input.set_attribute(name, value);
        }
        let heard = rinch_core::events::register_input_handler(
            rinch_core::events::InputCallback::new(|_| {}),
        );
        input.set_attribute("data-oninput", &heard.0.to_string());
        root.append_child(&input);
        id_in.set(input.node_id().0);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    (app, id.get())
}

fn attr(app: &RinchApp, id: u64, name: &str) -> Option<String> {
    let doc = app.doc.as_ref().unwrap().borrow();
    doc.tree.nodes[id].attributes().get(name).map(String::from)
}

#[test]
fn a_range_follows_its_own_finger() {
    for ending in ENDINGS {
        let (mut app, _id) = mount_input(&[("type", "range"), ("value", "10")]);
        down(&mut app, B, EMPTY);
        down(&mut app, A, (150.0, 60.0));
        assert!(app.range_drag.is_some(), "precondition: dragging the thumb");
        wander_and_end(&mut app, B, (231.0, 391.0), ending);
        assert!(app.range_drag.is_some(), "{ending:?} ended it");
        lift(&mut app, A, (150.0, 60.0));
        assert!(app.range_drag.is_none());
    }
}

#[test]
fn a_field_selection_follows_and_autoscrolls_to_its_own_finger() {
    for ending in ENDINGS {
        let (mut app, id) = mount_input(&[("type", "text"), ("value", "several words in here")]);
        down(&mut app, B, EMPTY);
        down(&mut app, A, (90.0, 60.0));
        moved(&mut app, A, (120.0, 60.0));
        let head = attr(&app, id, "data-cursor-pos");
        moved(&mut app, B, (611.0, 391.0));
        // Finger A is inside the field, so there is nothing to scroll to.
        assert!(!app.tick_field_select_auto_scroll(), "scrolled to B");
        wander_and_end(&mut app, B, (40.0, 391.0), ending);
        assert!(app.field_select_held(), "{ending:?} ended it");
        assert_eq!(attr(&app, id, "data-cursor-pos"), head, "{ending:?}");
        lift(&mut app, A, (120.0, 60.0));
        assert!(!app.field_select_held());
    }
}

#[test]
fn active_stays_on_what_its_own_finger_presses() {
    let active = |app: &RinchApp| {
        let doc = app.doc.as_ref().unwrap().borrow();
        doc.tree.interaction.active_node
    };
    for ending in ENDINGS {
        let (mut app, _log) = drag_page::mount();
        down(&mut app, B, drag_page::ELSEWHERE);
        down(&mut app, A, drag_page::PROBE);
        let pressed = active(&app);
        assert!(pressed.is_some(), "precondition");
        wander_and_end(&mut app, B, (511.0, 402.0), ending);
        assert_eq!(active(&app), pressed, "{ending:?}");
        cancel(&mut app, A);
        assert_eq!(active(&app), None);
    }
}

// ── The second finger comes down during, or stays after ────────────────────

/// One gesture at a time: the second press cancels the first finger's drag,
/// and what it arms is its own. The first finger, still down, can no more
/// drive or end that than a second one could before.
#[test]
fn a_second_press_takes_over_and_the_first_finger_cannot_end_it() {
    for ending in ENDINGS {
        let (mut app, log) = drag_page::mount();
        down(&mut app, A, drag_page::ARM);
        moved(&mut app, A, drag_page::LAST_MOVE);
        down(&mut app, B, (47.0, 23.0));
        assert_eq!(*log.cancels.borrow(), [drag_page::LAST_MOVE]);
        wander_and_end(&mut app, A, (511.0, 402.0), ending);
        assert!(log.ends.borrow().is_empty(), "{ending:?} committed B's");
        assert_eq!(log.cancels.borrow().len(), 1, "{ending:?} cancelled B's");
        lift(&mut app, B, (219.0, 135.0));
        assert_eq!(*log.ends.borrow(), [(219.0, 135.0)], "{ending:?}");
    }
}

/// The second finger outlasts the gesture: its end adds nothing, and the
/// first finger's next press is an ordinary one.
#[test]
fn a_second_finger_ending_after_the_first_adds_nothing() {
    for ending in ENDINGS {
        let (mut app, log) = drag_page::mount();
        down(&mut app, B, drag_page::ELSEWHERE);
        for round in 1..=2 {
            down(&mut app, A, drag_page::ARM);
            lift(&mut app, A, (219.0, 135.0));
            assert_eq!(log.ends.borrow().len(), round);
        }
        wander_and_end(&mut app, B, (511.0, 402.0), ending);
        assert_eq!(log.ends.borrow().len(), 2, "{ending:?}");
        assert!(log.cancels.borrow().is_empty(), "{ending:?}");
    }
}

// ── Beside other pointers ──────────────────────────────────────────────────

/// A render surface with pointer events at (300, 300), 200x100, beside a box
/// at the origin that arms a `Drag` for a press of any button, and a link
/// in text below it that arms the same when it is clicked, so on the release.
fn mount_surface() -> (RinchApp, Rc<RefCell<Vec<String>>>) {
    let heard: Rc<RefCell<Vec<String>>> = Rc::default();
    let surface = create_render_surface();
    surface.set_pointer_events(true);
    let told = heard.clone();
    surface.set_event_handler(move |e| {
        use crate::render_surface::SurfaceEvent as S;
        let said = match e {
            S::PointerMove { x, y, pointer } => format!("move {} {x},{y}", pointer.id),
            S::PointerUp { pointer, .. } => format!("up {}", pointer.id),
            S::PointerCancel { pointer } => format!("cancel {}", pointer.id),
            _ => return,
        };
        told.borrow_mut().push(said);
    });
    let told = heard.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px; position: relative");
        let arm = scope.create_element("div");
        arm.set_attribute("style", "position: absolute; width: 100px; height: 100px");
        let told = told.clone();
        let press = scope.register_handler(move || {
            let (m, e, c) = (told.clone(), told.clone(), told.clone());
            rinch_core::Drag::absolute()
                .on_move(move |x, y| m.borrow_mut().push(format!("drag {x},{y}")))
                .on_end(move |_, _| e.borrow_mut().push("drag end".into()))
                .on_cancel(move |_, _| c.borrow_mut().push("drag cancel".into()))
                .start();
        });
        arm.set_attribute("data-onmousedown", &press.0.to_string());
        root.append_child(&arm);
        let text = scope.create_element("p");
        text.set_attribute(
            "style",
            "position: absolute; top: 200px; margin: 0; font-size: 20px; user-select: text",
        );
        let link = scope.create_element("a");
        link.set_attribute("href", "#");
        link.set_attribute("data-rid", &press.0.to_string());
        link.append_child(&scope.create_text("a link in selectable text"));
        text.append_child(&link);
        root.append_child(&text);
        let frame = scope.create_element("div");
        frame.set_attribute(
            "style",
            "position: absolute; left: 300px; top: 300px; width: 200px; height: 100px",
        );
        let child = crate::render_surface::RenderSurface {
            surface: Some(surface.clone()),
            ..Default::default()
        }
        .render(scope, &[]);
        frame.append_child(&child);
        root.append_child(&frame);
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    (app, heard)
}

/// A finger on a surface goes on drawing there while another drags, and
/// neither one's end reaches the other's.
#[test]
fn a_surfaces_finger_and_a_drags_finger_do_not_mix() {
    for (ending, said) in [(Ending::Lift, "up 11"), (Ending::Cancel, "cancel 11")] {
        let (mut app, heard) = mount_surface();
        down(&mut app, B, (320.0, 320.0));
        down(&mut app, A, (50.0, 50.0));
        heard.borrow_mut().clear();
        moved(&mut app, B, (340.0, 330.0));
        moved(&mut app, A, (60.0, 55.0));
        match ending {
            Ending::Lift => {
                let (x, y, button) = (340.0, 330.0, MouseButton::Left);
                from(&mut app, finger(B), PlatformEvent::MouseUp { x, y, button });
            }
            Ending::Cancel => cancel(&mut app, B),
        }
        moved(&mut app, A, (70.0, 57.0));
        let (x, y, button) = (70.0, 57.0, MouseButton::Left);
        from(&mut app, finger(A), PlatformEvent::MouseUp { x, y, button });
        let heard = heard.borrow();
        let heard: Vec<&str> = heard.iter().map(String::as_str).collect();
        assert_eq!(
            heard,
            [
                "move 11 40,30",
                "drag 60,55",
                said,
                "drag 70,57",
                "drag end"
            ],
            "{ending:?}"
        );
    }
}

/// A `Drag` belongs to the press that armed it, whichever button: a finger
/// tapping while the mouse drags with its right button ends it only as any
/// left press does, and a mouse moved or right-clicked beside a finger's drag
/// is not its finger.
#[test]
fn the_mouse_beside_a_fingers_drag_is_another_pointer() {
    let (mut app, heard) = mount_surface();
    down(&mut app, A, (50.0, 50.0));
    let mouse = SurfacePointer::mouse(false);
    let (x, y, button) = (211.0, 57.0, MouseButton::Right);
    from(&mut app, mouse, PlatformEvent::MouseMove { x, y });
    from(&mut app, mouse, PlatformEvent::MouseDown { x, y, button });
    from(&mut app, mouse, PlatformEvent::MouseUp { x, y, button });
    assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
    lift(&mut app, A, (61.0, 53.0));
    assert_eq!(*heard.borrow(), ["drag 61,53", "drag end"]);
    heard.borrow_mut().clear();

    // Armed by the mouse's right button: the mouse's to move and to end.
    let (x, y) = (50.0, 50.0);
    from(&mut app, mouse, PlatformEvent::MouseDown { x, y, button });
    moved(&mut app, A, (71.0, 63.0));
    assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
    from(&mut app, mouse, PlatformEvent::MouseUp { x, y, button });
    assert_eq!(*heard.borrow(), ["drag end"]);
}

/// The OS saying no *mouse* button is held (#381) says nothing of a finger.
#[test]
fn the_proof_of_a_missed_mouse_release_leaves_a_fingers_drag() {
    let (mut app, log) = drag_page::mount();
    down(&mut app, A, drag_page::ARM);
    let (x, y) = drag_page::ELSEWHERE;
    {
        let _proof = crate::app::released_buttons::report();
        from(
            &mut app,
            SurfacePointer::mouse(false),
            PlatformEvent::MouseMove { x, y },
        );
    }
    assert!(log.cancels.borrow().is_empty());
    lift(&mut app, A, (219.0, 135.0));
    assert_eq!(*log.ends.borrow(), [(219.0, 135.0)]);
}

/// A drag started with nothing held (a timer, a shortcut) after a tap is not
/// the lifted finger's: the mouse drives it, and a click places it.
#[test]
fn a_drag_armed_after_a_tap_follows_any_pointer() {
    for ending in ENDINGS {
        let (mut app, _log) = drag_page::mount();
        down(&mut app, A, drag_page::ELSEWHERE);
        wander_and_end(&mut app, A, drag_page::ELSEWHERE, ending);
        let moves = Rc::new(Cell::new(0));
        let count = moves.clone();
        rinch_core::Drag::absolute()
            .on_move(move |_, _| count.set(count.get() + 1))
            .start();
        let (x, y) = drag_page::LAST_MOVE;
        let mouse = SurfacePointer::mouse(false);
        from(&mut app, mouse, PlatformEvent::MouseMove { x, y });
        assert_eq!(moves.get(), 1, "{ending:?}");
        rinch_core::Drag::cancel();
    }
}

/// The same for one that a link's click starts, while the finger comes up.
#[test]
fn a_drag_armed_by_a_lift_follows_any_pointer() {
    let (mut app, heard) = mount_surface();
    down(&mut app, A, (50.0, 212.0));
    assert!(!rinch_core::Drag::is_active(), "precondition: held");
    lift(&mut app, A, (50.0, 212.0));
    assert!(
        rinch_core::Drag::is_active(),
        "precondition: the click armed it"
    );
    heard.borrow_mut().clear();
    let (x, y) = (211.0, 57.0);
    from(
        &mut app,
        SurfacePointer::mouse(false),
        PlatformEvent::MouseMove { x, y },
    );
    assert_eq!(*heard.borrow(), ["drag 211,57"]);
    rinch_core::Drag::cancel();
}

/// Android, an embed host and the debug server name no pointer. Their events
/// may be anyone's, so they drive and end every gesture as they always did.
#[test]
fn an_unnamed_pointer_is_any_pointer() {
    let button = MouseButton::Left;
    let (x, y) = (219.0, 135.0);
    // A finger's drag, an unnamed release.
    let (mut app, log) = drag_page::mount();
    down(&mut app, A, drag_page::ARM);
    send(&mut app, PlatformEvent::MouseMove { x, y });
    send(&mut app, PlatformEvent::MouseUp { x, y, button });
    assert_eq!(*log.ends.borrow(), [(x, y)]);
    // An unnamed drag, a finger's release.
    let (ax, ay) = drag_page::ARM;
    send(
        &mut app,
        PlatformEvent::MouseDown {
            x: ax,
            y: ay,
            button,
        },
    );
    lift(&mut app, B, (x, y));
    assert_eq!(log.ends.borrow().len(), 2);
    // An unnamed cancel ends a finger's drag too.
    down(&mut app, A, drag_page::ARM);
    send(&mut app, PlatformEvent::PointerCancel);
    assert_eq!(log.cancels.borrow().len(), 1);
    assert!(!rinch_core::Drag::is_active());
}
