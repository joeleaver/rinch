//! A desktop pointer-capture drag whose release was swallowed heals itself on
//! the pointer's next move, from the OS's own account of the buttons (issue
//! #381), driven through the shell as winit drives it: `new_events`, the
//! window's events, `about_to_wait`. The OS is a fake
//! (`held_buttons::fake`); everything after it is the real path.
//!
//! The fixture is a dashboard card, the shape this was asked for: the card
//! moves with a pointer-capture drag from a press on its body and resizes
//! with one from a press on its corner handle. Each drag commits in `on_end`
//! and puts the card back in `on_cancel`. Every point is off every other, so
//! a callback handed the wrong one reads a different number.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use winit::event::{ButtonSource, ElementState, MouseButton as WinitButton, PointerSource};

use super::layer_drain_2829_tests::NoOsLoop;
use super::release_watch::{ASK_INTERVAL, SETTLE, clock};
use super::*;
use crate::render_surface::{SurfaceEvent, SurfaceMouseButton};
use crate::shell::held_buttons::fake;

/// The card's body, (100,80)-(340,240) less its corner handle.
const BODY: (f64, f64) = (153.0, 117.0);
/// The corner handle, (324,224)-(340,240).
const HANDLE: (f64, f64) = (331.0, 233.0);
/// On a render surface beside the card, (500,80)-(600,180).
const PAD: (f64, f64) = (541.0, 127.0);

/// What the card's drags did.
#[derive(Debug, Default)]
struct Card {
    /// Every `on_move`, as the drag saw it.
    moves: Vec<(f32, f32)>,
    /// Every `on_end` (a commit) and `on_cancel` (a put-back).
    ends: Vec<(f32, f32)>,
    cancels: Vec<(f32, f32)>,
    /// The presses and releases the render surface heard.
    pad: Vec<(&'static str, SurfaceMouseButton)>,
}

/// The card, on a runtime whose release watch runs on a frozen clock that
/// only [`settle`] moves.
fn mount() -> (RinchRuntime, Rc<RefCell<Card>>, clock::Frozen) {
    rinch_core::mark_host_thread();
    let frozen = clock::freeze();
    let card = Rc::new(RefCell::new(Card::default()));
    let log = card.clone();
    let mut runtime = RinchRuntime::new(
        "t",
        800,
        600,
        move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let body = scope.create_element("div");
            body.set_attribute(
                "style",
                "position: absolute; left: 100px; top: 80px; width: 240px; height: 160px",
            );
            let handle = scope.create_element("div");
            handle.set_attribute(
                "style",
                "position: absolute; right: 0px; bottom: 0px; width: 16px; height: 16px",
            );
            // Moving and resizing arm the same kind of drag; what differs is
            // which press armed it, which the fixture does not need to know.
            for node in [&body, &handle] {
                let log = log.clone();
                let rid = scope.register_handler(move || {
                    let (m, e, c) = (log.clone(), log.clone(), log.clone());
                    rinch_core::Drag::absolute()
                        .on_move(move |x, y| m.borrow_mut().moves.push((x, y)))
                        .on_end(move |x, y| e.borrow_mut().ends.push((x, y)))
                        .on_cancel(move |x, y| c.borrow_mut().cancels.push((x, y)))
                        .start();
                });
                node.set_attribute("data-rid", &rid.0.to_string());
            }
            body.append_child(&handle);
            root.append_child(&body);
            let held = scope.create_element("div");
            held.set_attribute(
                "style",
                "position: absolute; left: 500px; top: 80px; width: 100px; height: 100px",
            );
            let pad = crate::render_surface::create_render_surface();
            let heard = log.clone();
            pad.set_event_handler(move |e| match e {
                SurfaceEvent::MouseDown { button, .. } => {
                    heard.borrow_mut().pad.push(("down", button))
                }
                SurfaceEvent::MouseUp { button, .. } => heard.borrow_mut().pad.push(("up", button)),
                _ => {}
            });
            let pad = crate::render_surface::RenderSurface {
                surface: Some(pad),
                ..Default::default()
            };
            held.append_child(&rinch_core::Component::render(&pad, scope, &[]));
            root.append_child(&held);
            root
        },
        &[],
    );
    runtime.main.app.mount_component(800.0, 600.0);
    runtime.main.app.resolve_and_repaint(800.0, 600.0);
    (runtime, card, frozen)
}

fn turn_start(runtime: &mut RinchRuntime) {
    runtime.new_events(&NoOsLoop, winit::event::StartCause::Poll);
}

fn turn_end(runtime: &mut RinchRuntime) {
    runtime.about_to_wait(&NoOsLoop);
}

fn moved(runtime: &mut RinchRuntime, (x, y): (f64, f64)) {
    runtime.window_event_for(
        WindowRole::Main,
        &NoOsLoop,
        WindowEvent::PointerMoved {
            device_id: None,
            position: (x, y).into(),
            primary: true,
            source: PointerSource::Mouse,
        },
    );
}

fn button(runtime: &mut RinchRuntime, state: ElementState, at: (f64, f64)) {
    mouse_button(runtime, WinitButton::Left, state, at);
}

fn mouse_button(
    runtime: &mut RinchRuntime,
    button: WinitButton,
    state: ElementState,
    (x, y): (f64, f64),
) {
    runtime.window_event_for(
        WindowRole::Main,
        &NoOsLoop,
        WindowEvent::PointerButton {
            device_id: None,
            state,
            position: (x, y).into(),
            primary: true,
            button: ButtonSource::Mouse(button),
            is_macos_activation_click: false,
        },
    );
}

/// One whole turn: its events, then its end.
fn turn(runtime: &mut RinchRuntime, events: impl FnOnce(&mut RinchRuntime)) {
    turn_start(runtime);
    events(runtime);
    turn_end(runtime);
}

/// Press at `at`, then drag to `to` with the button held: a live drag.
fn grab(runtime: &mut RinchRuntime, at: (f64, f64), to: (f64, f64)) {
    let _held = fake::set(Some(true));
    turn(runtime, |rt| {
        moved(rt, at);
        button(rt, ElementState::Pressed, at);
    });
    turn(runtime, |rt| moved(rt, to));
}

fn settle() {
    clock::advance(SETTLE + Duration::from_millis(15));
}

/// Long enough that the next turn's end may ask the OS again (#3661): the
/// press's own turn asked last.
fn ask_again() {
    clock::advance(ASK_INTERVAL + Duration::from_millis(7));
}

fn as_f32((x, y): (f64, f64)) -> (f32, f32) {
    (x as f32, y as f32)
}

/// The issue's shape, for a card move and a card resize: the release is
/// swallowed, and the drag no longer follows a pointer with no button held.
/// It ends through `on_cancel` — the card goes back — exactly once, at the
/// last point `on_move` saw; the release arriving late commits nothing.
/// Before #381 the drag followed the pointer until the next press.
#[test]
fn a_stranded_card_move_or_resize_heals_on_a_later_move() {
    for (grabbed, first, second, third) in [
        (BODY, (217.0, 163.0), (263.0, 191.0), (301.0, 229.0)),
        (HANDLE, (389.0, 271.0), (421.0, 297.0), (457.0, 333.0)),
    ] {
        let (mut runtime, card, _clock) = mount();
        grab(&mut runtime, grabbed, first);
        assert_eq!(
            card.borrow().moves,
            vec![as_f32(first)],
            "precondition: live"
        );

        // The release is swallowed: the OS says nothing is held.
        let _released = fake::set(Some(false));
        ask_again();
        turn(&mut runtime, |rt| moved(rt, second));
        assert_eq!(
            card.borrow().moves,
            vec![as_f32(first), as_f32(second)],
            "the first answer only suspects: the move still drives the drag"
        );
        assert!(card.borrow().cancels.is_empty());

        settle();
        turn(&mut runtime, |rt| moved(rt, third));
        let c = card.borrow();
        assert_eq!(
            c.cancels,
            vec![as_f32(second)],
            "put back once, at the last move"
        );
        assert!(c.ends.is_empty(), "nothing committed");
        assert_eq!(c.moves.len(), 2, "the healing move drives nothing");
        drop(c);

        // A late release, and more moves: nothing more happens.
        turn(&mut runtime, |rt| {
            moved(rt, first);
            button(rt, ElementState::Released, first);
        });
        settle();
        turn(&mut runtime, |rt| moved(rt, second));
        let c = card.borrow();
        assert_eq!(c.cancels.len(), 1, "exactly once");
        assert!(c.ends.is_empty(), "the late release commits nothing");
        assert_eq!(c.moves.len(), 2);
    }
}

/// The race the settle is for. The OS has processed the release but winit has
/// not delivered it yet, so the OS says "nothing held" while the release is
/// in flight. The turn that delivers it hands the app the move queued before
/// it first — when the next event (here a wheel notch) arrives, before the
/// release — and that move must not cancel the drag, however long after the
/// first answer the turn comes (a slow frame): only the end of a turn judges.
/// The release commits, once.
#[test]
fn a_release_still_in_flight_commits_instead_of_being_cancelled() {
    for slow_frame in [false, true] {
        let (mut runtime, card, _clock) = mount();
        grab(&mut runtime, BODY, (217.0, 163.0));

        let _released = fake::set(Some(false));
        ask_again();
        turn(&mut runtime, |rt| moved(rt, (263.0, 191.0)));
        if slow_frame {
            settle();
        }
        turn(&mut runtime, |rt| {
            moved(rt, (271.0, 197.0));
            rt.window_event_for(
                WindowRole::Main,
                &NoOsLoop,
                WindowEvent::MouseWheel {
                    device_id: None,
                    delta: winit::event::MouseScrollDelta::LineDelta(0.0, -1.0),
                    phase: winit::event::TouchPhase::Moved,
                    source: winit::event::ScrollSource::Unknown,
                },
            );
            button(rt, ElementState::Released, (271.0, 197.0));
        });
        let c = card.borrow();
        assert_eq!(
            c.ends,
            vec![(271.0, 197.0)],
            "slow frame {slow_frame}: committed"
        );
        assert!(
            c.cancels.is_empty(),
            "slow frame {slow_frame}: not cancelled"
        );
    }
}

/// A turn that began too soon after the first answer confirms nothing even
/// when no release comes in it: only a turn begun after the settle has read
/// every event the OS had generated by its answer.
#[test]
fn a_turn_begun_within_the_settle_confirms_nothing() {
    let (mut runtime, card, _clock) = mount();
    grab(&mut runtime, BODY, (217.0, 163.0));
    let _released = fake::set(Some(false));
    ask_again();
    turn(&mut runtime, |rt| moved(rt, (263.0, 191.0)));
    clock::advance(SETTLE - Duration::from_millis(5));
    turn(&mut runtime, |rt| moved(rt, (279.0, 203.0)));
    assert!(card.borrow().cancels.is_empty());
    assert_eq!(card.borrow().moves.len(), 3, "still live");
}

/// Where the OS cannot answer (Wayland), or says a button is still held,
/// nothing is ended: the drag goes on, and its release commits it.
#[test]
fn held_or_unknown_ends_nothing() {
    for answer in [Some(true), None] {
        let (mut runtime, card, _clock) = mount();
        grab(&mut runtime, BODY, (217.0, 163.0));
        let _os = fake::set(answer);
        ask_again();
        turn(&mut runtime, |rt| moved(rt, (263.0, 191.0)));
        settle();
        turn(&mut runtime, |rt| moved(rt, (301.0, 229.0)));
        turn(&mut runtime, |rt| {
            moved(rt, (311.0, 233.0));
            button(rt, ElementState::Released, (311.0, 233.0));
        });
        let c = card.borrow();
        assert!(c.cancels.is_empty(), "{answer:?}: nothing cancelled");
        assert_eq!(
            c.ends,
            vec![(311.0, 233.0)],
            "{answer:?}: committed by its release"
        );
        assert_eq!(c.moves.len(), 4, "{answer:?}: every move drove it");
    }
}

/// A fresh press between the first answer and the confirmation starts the
/// watch over: the new drag it arms is not ended by the old suspicion.
#[test]
fn a_new_press_starts_the_watch_over() {
    let (mut runtime, card, _clock) = mount();
    grab(&mut runtime, BODY, (217.0, 163.0));
    let _released = fake::set(Some(false));
    ask_again();
    turn(&mut runtime, |rt| moved(rt, (263.0, 191.0)));
    settle();
    // The next press heals the stranded drag itself (#381's press proof) and
    // arms a new one. The OS still says nothing is held as that turn ends:
    // the new press was quick, and its release is already on its way. The
    // old suspicion must not judge the new press: the press started the
    // watch over, so this answer only suspects.
    turn(&mut runtime, |rt| {
        moved(rt, BODY);
        button(rt, ElementState::Pressed, BODY);
    });
    assert_eq!(
        card.borrow().cancels.len(),
        1,
        "the press ended the stranded drag"
    );
    turn(&mut runtime, |rt| moved(rt, (229.0, 173.0)));
    assert_eq!(
        card.borrow().cancels.len(),
        1,
        "the new drag is only suspected, not ended by the old suspicion"
    );
    assert_eq!(card.borrow().moves.last(), Some(&(229.0, 173.0)));
}

/// A drag armed by no mouse press the shell saw (an injected debug press, a
/// timer, a touch) is not judged by the mouse's buttons.
#[test]
fn a_drag_no_mouse_press_armed_is_not_judged() {
    let (mut runtime, card, _clock) = mount();
    // The press reaches the app without the shell's winit path.
    runtime.main.app.cursor_pos = Some(as_f32(BODY));
    runtime.dispatch_event(
        WindowRole::Main,
        PlatformEvent::MouseDown {
            x: BODY.0 as f32,
            y: BODY.1 as f32,
            button: rinch_platform::MouseButton::Left,
        },
        &NoOsLoop,
    );
    let _released = fake::set(Some(false));
    turn(&mut runtime, |rt| moved(rt, (263.0, 191.0)));
    settle();
    turn(&mut runtime, |rt| moved(rt, (301.0, 229.0)));
    assert!(card.borrow().cancels.is_empty());
    assert_eq!(card.borrow().moves.len(), 2, "both moves drove it");
}

/// A dragged press costs the OS one question per [`ASK_INTERVAL`], asked only
/// on a turn with a mouse move (#3661). Before, every turn's end asked: on
/// X11 a round trip to the server per pointer move. A second of a live drag
/// at 250 turns a second asked 250 times; now 20. Two hundred turns with no
/// move (frames of an auto-scroll under a resting pointer) asked 200 times;
/// now never.
#[test]
fn a_held_press_is_asked_once_per_interval_and_only_on_a_move() {
    let (mut runtime, card, _clock) = mount();
    grab(&mut runtime, BODY, (217.0, 163.0));
    let _held = fake::set(Some(true));
    let before = fake::questions();
    for _ in 0..200 {
        clock::advance(Duration::from_millis(4));
        turn(&mut runtime, |_| {});
    }
    assert_eq!(fake::questions(), before, "no move, no question");
    let before = fake::questions();
    for i in 0..250 {
        clock::advance(Duration::from_millis(4));
        turn(&mut runtime, |rt| moved(rt, (217.0 + f64::from(i), 163.0)));
    }
    // The first move's turn asks (the last question, the grab's, was 800 ms
    // ago: the idle turns asked nothing), then each turn begun 52 ms (13
    // turns) after the last question.
    assert_eq!(fake::questions() - before, 1 + (250 - 1) / 13);
    assert_eq!(card.borrow().moves.len(), 251, "every move drove the drag");
    assert!(card.borrow().cancels.is_empty());
}

/// A mouse press that holds no pointer (a click on nothing) never asks the
/// OS, however long it is held and however the pointer moves: only a press
/// gesture can be stranded. Removing that gate only costs questions, so
/// only the count can see it (#3661).
#[test]
fn a_press_that_holds_no_pointer_never_asks() {
    let (mut runtime, card, _clock) = mount();
    let _released = fake::set(Some(false));
    let before = fake::questions();
    let nothing = (700.0, 500.0);
    turn(&mut runtime, |rt| {
        moved(rt, nothing);
        button(rt, ElementState::Pressed, nothing);
    });
    assert!(
        !runtime.main.app.press_holds_pointer(),
        "precondition: a press on nothing holds no pointer"
    );
    for i in 0..40 {
        ask_again();
        turn(&mut runtime, |rt| moved(rt, (690.0 - f64::from(i), 500.0)));
    }
    assert_eq!(fake::questions(), before);
    assert!(card.borrow().moves.is_empty() && card.borrow().cancels.is_empty());
}

/// A right button that joined a left press on a render surface and is held on
/// after it: its lost release ends its press too (#3981).
#[test]
fn a_right_button_that_outlives_the_left_one_is_judged_too() {
    use SurfaceMouseButton::{Left, Right};
    let (mut runtime, card, _clock) = mount();
    let held = fake::set(Some(true));
    turn(&mut runtime, |rt| {
        moved(rt, PAD);
        mouse_button(rt, WinitButton::Left, ElementState::Pressed, PAD);
        mouse_button(rt, WinitButton::Right, ElementState::Pressed, PAD);
        mouse_button(rt, WinitButton::Left, ElementState::Released, PAD);
    });
    let mut heard = vec![("down", Left), ("down", Right), ("up", Left)];
    assert_eq!(
        card.borrow().pad,
        heard,
        "precondition: the right one is held"
    );
    drop(held);

    let _released = fake::set(Some(false));
    ask_again();
    turn(&mut runtime, |rt| moved(rt, (547.0, 131.0)));
    assert_eq!(card.borrow().pad, heard, "the first answer only suspects");
    settle();
    turn(&mut runtime, |rt| moved(rt, (553.0, 139.0)));
    heard.push(("up", Right));
    assert_eq!(card.borrow().pad, heard);
}
