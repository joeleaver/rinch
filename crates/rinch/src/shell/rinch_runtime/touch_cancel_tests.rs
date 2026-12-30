//! A finger the system stops tracking without a release (a rejected palm, a
//! compositor gesture taking the touch over) ends its press in the document
//! as `pointercancel` does on the web: `Drag::on_cancel` and `ondragend` run,
//! and nothing is committed: no `on_end`, no click, no drop. Driven through
//! the shell as winit reports it: `PointerButton` pressed, then `PointerLeft`
//! with no `PointerButton` released between them.

use std::cell::RefCell;
use std::rc::Rc;

use winit::event::{ButtonSource, ElementState, FingerId, PointerKind, PointerSource};

use super::layer_drain_2829_tests::NoOsLoop;
use super::*;

/// On the box that arms a pointer-capture drag.
const HANDLE: (f64, f64) = (50.0, 50.0);
/// On the `draggable` row.
const ROW: (f64, f64) = (50.0, 150.0);

type Log = Rc<RefCell<Vec<&'static str>>>;

/// A box that starts a `Drag` on press, above a draggable row that can be
/// clicked. Every callback logs its name.
fn mount() -> (RinchRuntime, Log) {
    rinch_core::mark_host_thread();
    let log = Log::default();
    let told = log.clone();
    let mut runtime = RinchRuntime::new(
        "t",
        400,
        300,
        move |scope: &mut RenderScope| {
            let say = |scope: &mut RenderScope, what: &'static str| {
                let log = told.clone();
                let id = scope.register_handler(move || log.borrow_mut().push(what));
                id.0.to_string()
            };
            let root = scope.create_element("div");
            let handle = scope.create_element("div");
            handle.set_attribute("style", "width: 400px; height: 100px");
            let log = told.clone();
            let press = scope.register_handler(move || {
                let (e, c) = (log.clone(), log.clone());
                rinch_core::Drag::absolute()
                    .on_end(move |_, _| e.borrow_mut().push("end"))
                    .on_cancel(move |_, _| c.borrow_mut().push("cancel"))
                    .start();
            });
            handle.set_attribute("data-onmousedown", &press.0.to_string());
            let row = scope.create_element("div");
            row.set_attribute("style", "width: 400px; height: 100px");
            row.set_attribute("draggable", "true");
            row.set_attribute("data-rid", &say(scope, "click"));
            row.set_attribute("data-ondragstart", &say(scope, "dragstart"));
            row.set_attribute("data-ondragend", &say(scope, "dragend"));
            root.append_child(&handle);
            root.append_child(&row);
            root
        },
        &[],
    );
    runtime.main.app.mount_component(400.0, 300.0);
    runtime.main.app.resolve_and_repaint(400.0, 300.0);
    (runtime, log)
}

fn send(runtime: &mut RinchRuntime, event: WindowEvent) {
    runtime.window_event_for(WindowRole::Main, &NoOsLoop, event);
}

fn button(runtime: &mut RinchRuntime, raw: usize, state: ElementState, (x, y): (f64, f64)) {
    send(
        runtime,
        WindowEvent::PointerButton {
            device_id: None,
            state,
            position: (x, y).into(),
            primary: raw == 0,
            button: ButtonSource::Touch {
                finger_id: FingerId::from_raw(raw),
                force: None,
            },
            is_macos_activation_click: false,
        },
    );
}

fn moved(runtime: &mut RinchRuntime, raw: usize, (x, y): (f64, f64)) {
    send(
        runtime,
        WindowEvent::PointerMoved {
            device_id: None,
            position: (x, y).into(),
            primary: raw == 0,
            source: PointerSource::Touch {
                finger_id: FingerId::from_raw(raw),
                force: None,
            },
        },
    );
    // Moves are handed on at the turn's end.
    runtime.about_to_wait(&NoOsLoop);
}

fn left(runtime: &mut RinchRuntime, raw: usize) {
    send(
        runtime,
        WindowEvent::PointerLeft {
            device_id: None,
            primary: raw == 0,
            position: None,
            kind: PointerKind::Touch(FingerId::from_raw(raw)),
        },
    );
}

#[test]
fn a_cancelled_touch_cancels_the_drag_its_press_armed() {
    let (mut runtime, log) = mount();
    button(&mut runtime, 0, ElementState::Pressed, HANDLE);
    assert!(log.borrow().is_empty(), "precondition: held");
    left(&mut runtime, 0);
    assert_eq!(*log.borrow(), ["cancel"]);
    // The finger comes back elsewhere: nothing is left of the first press.
    button(&mut runtime, 0, ElementState::Pressed, (50.0, 250.0));
    button(&mut runtime, 0, ElementState::Released, (50.0, 250.0));
    left(&mut runtime, 0);
    assert_eq!(*log.borrow(), ["cancel"]);
}

/// winit says a finger left after its release too: that is no cancel.
#[test]
fn a_lifted_touch_commits_and_its_leave_adds_nothing() {
    let (mut runtime, log) = mount();
    button(&mut runtime, 0, ElementState::Pressed, HANDLE);
    button(&mut runtime, 0, ElementState::Released, HANDLE);
    left(&mut runtime, 0);
    assert_eq!(*log.borrow(), ["end"]);
}

#[test]
fn a_cancelled_touch_on_a_draggable_neither_clicks_nor_goes_on_dragging() {
    let (mut runtime, log) = mount();
    button(&mut runtime, 0, ElementState::Pressed, ROW);
    left(&mut runtime, 0);
    assert!(log.borrow().is_empty(), "a click waiting for its release");
    // Dragged, then cancelled: the drag ends there, and the next press is its own.
    button(&mut runtime, 0, ElementState::Pressed, ROW);
    moved(&mut runtime, 0, (90.0, 160.0));
    assert_eq!(*log.borrow(), ["dragstart"], "precondition: dragging");
    left(&mut runtime, 0);
    assert_eq!(*log.borrow(), ["dragstart", "dragend"]);
    button(&mut runtime, 0, ElementState::Pressed, ROW);
    button(&mut runtime, 0, ElementState::Released, ROW);
    assert_eq!(*log.borrow(), ["dragstart", "dragend", "click"]);
}

/// A pen that leaves the tablet's reach without a release ends as a finger the
/// system cancels does; one that lifted first has nothing left to end (#3981).
#[test]
fn a_pen_that_vanishes_cancels_its_press() {
    use winit::event::{TabletToolButton, TabletToolKind};
    let kind = TabletToolKind::Pen;
    let tip = |runtime: &mut RinchRuntime, state| {
        send(
            runtime,
            WindowEvent::PointerButton {
                device_id: None,
                state,
                position: HANDLE.into(),
                primary: true,
                button: ButtonSource::TabletTool {
                    kind,
                    button: TabletToolButton::Contact,
                    data: Default::default(),
                },
                is_macos_activation_click: false,
            },
        );
    };
    for (lifted, want) in [(false, "cancel"), (true, "end")] {
        let (mut runtime, log) = mount();
        tip(&mut runtime, ElementState::Pressed);
        if lifted {
            tip(&mut runtime, ElementState::Released);
        }
        send(
            &mut runtime,
            WindowEvent::PointerLeft {
                device_id: None,
                primary: true,
                position: None,
                kind: PointerKind::TabletTool(kind),
            },
        );
        assert_eq!(*log.borrow(), [want], "lifted {lifted}");
        assert!(!runtime.main.pressed_pointers.is_down(TABLET_POINTER_ID));
    }
}

/// A finger that holds nothing (never pressed here) leaving cancels nothing.
#[test]
fn another_fingers_leave_without_a_press_cancels_nothing() {
    let (mut runtime, log) = mount();
    button(&mut runtime, 0, ElementState::Pressed, HANDLE);
    left(&mut runtime, 1);
    assert!(log.borrow().is_empty());
    button(&mut runtime, 0, ElementState::Released, HANDLE);
    assert_eq!(*log.borrow(), ["end"]);
}

/// A second finger resting on the page while the first one drags: moved, then
/// lifted or taken away, it neither commits nor cancels the drag.
#[test]
fn a_second_fingers_end_leaves_the_first_ones_drag() {
    const BLANK: (f64, f64) = (50.0, 250.0);
    for cancelled in [false, true] {
        let (mut runtime, log) = mount();
        button(&mut runtime, 1, ElementState::Pressed, BLANK);
        button(&mut runtime, 0, ElementState::Pressed, HANDLE);
        moved(&mut runtime, 1, (120.0, 230.0));
        if !cancelled {
            button(&mut runtime, 1, ElementState::Released, (120.0, 230.0));
        }
        left(&mut runtime, 1);
        assert!(log.borrow().is_empty(), "cancelled {cancelled}");
        button(&mut runtime, 0, ElementState::Released, HANDLE);
        left(&mut runtime, 0);
        assert_eq!(*log.borrow(), ["end"], "cancelled {cancelled}");
    }
}

/// The same for a press on a draggable: only its own finger's lift clicks it.
#[test]
fn a_second_fingers_end_does_not_click_what_the_first_one_presses() {
    for cancelled in [false, true] {
        let (mut runtime, log) = mount();
        button(&mut runtime, 1, ElementState::Pressed, (50.0, 250.0));
        button(&mut runtime, 0, ElementState::Pressed, ROW);
        if !cancelled {
            button(&mut runtime, 1, ElementState::Released, (90.0, 230.0));
        }
        left(&mut runtime, 1);
        assert!(log.borrow().is_empty(), "cancelled {cancelled}");
        button(&mut runtime, 0, ElementState::Released, ROW);
        assert_eq!(*log.borrow(), ["click"], "cancelled {cancelled}");
    }
}

/// A mouse's press and release are judged where the mouse is, not where a
/// finger resting on the screen last was (#3951).
#[test]
fn a_mouse_button_is_judged_at_the_mouses_own_position() {
    const BLANK: (f64, f64) = (50.0, 250.0);
    let mouse = |runtime: &mut RinchRuntime, state| {
        send(
            runtime,
            WindowEvent::PointerButton {
                device_id: None,
                state,
                position: ROW.into(),
                primary: true,
                button: ButtonSource::Mouse(winit::event::MouseButton::Left),
                is_macos_activation_click: false,
            },
        );
    };
    // The finger is the last to report before the press, or before the
    // release alone.
    for before_press in [true, false] {
        let (mut runtime, log) = mount();
        if !before_press {
            button(&mut runtime, 0, ElementState::Pressed, BLANK);
        }
        send(
            &mut runtime,
            WindowEvent::PointerMoved {
                device_id: None,
                position: ROW.into(),
                primary: true,
                source: PointerSource::Mouse,
            },
        );
        if before_press {
            button(&mut runtime, 0, ElementState::Pressed, BLANK);
        }
        mouse(&mut runtime, ElementState::Pressed);
        if !before_press {
            moved(&mut runtime, 0, (120.0, 230.0));
        }
        mouse(&mut runtime, ElementState::Released);
        assert_eq!(*log.borrow(), ["click"], "before the press: {before_press}");
    }
}

/// Moving a layer surface follows the finger that started it (#3951): a second
/// finger's touch, moves and end leave the move alone and are the page's, and
/// it takes no move over. Only the first finger's own end ends it.
#[test]
fn a_layer_move_follows_the_finger_that_started_it() {
    use super::fake_os_window::FakeOsWindow;
    let gesture = |runtime: &RinchRuntime| runtime.main.layer.as_ref().unwrap().gesture;
    // The app asks. Its window is there for that alone: it takes no cursor.
    let ask = |runtime: &mut RinchRuntime| {
        runtime.main.window = Some(FakeOsWindow::new(1.0, (400, 300)).into_window());
        assert!(runtime.main.start_layer_gesture(GestureKind::Move));
        runtime.main.window = None;
    };
    let place = |runtime: &RinchRuntime| runtime.main.layer.as_ref().unwrap().position;
    for cancelled in [false, true] {
        let (mut runtime, log) = mount();
        runtime.main.layer = Some(LayerState::new(Some((100.0, 100.0))));
        button(&mut runtime, 0, ElementState::Pressed, (50.0, 250.0));
        // Another pointer reports before the app asks for the move.
        moved(&mut runtime, 1, (200.0, 290.0));
        ask(&mut runtime);
        let started = gesture(&runtime).expect("a move");

        button(&mut runtime, 1, ElementState::Pressed, ROW);
        ask(&mut runtime);
        assert_eq!(gesture(&runtime), Some(started), "not taken over");
        moved(&mut runtime, 1, (51.0, 151.0));
        assert_eq!(place(&runtime), Some((100.0, 100.0)));
        if cancelled {
            left(&mut runtime, 1);
        } else {
            button(&mut runtime, 1, ElementState::Released, ROW);
            assert_eq!(*log.borrow(), ["click"], "the page's own finger");
        }
        assert_eq!(gesture(&runtime), Some(started), "cancelled {cancelled}");

        moved(&mut runtime, 0, (60.0, 255.0));
        assert_eq!(place(&runtime), Some((110.0, 105.0)));
        if cancelled {
            left(&mut runtime, 0);
        } else {
            button(&mut runtime, 0, ElementState::Released, (60.0, 255.0));
        }
        assert_eq!(gesture(&runtime), None, "cancelled {cancelled}");
    }
}
