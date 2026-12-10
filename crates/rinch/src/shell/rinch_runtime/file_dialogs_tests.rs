//! The runtime shows a file dialog for the window that asked, which ignores
//! input until it closes (#3146). The backend is a fake; no real dialog opens.

use super::*;
use crate::dialogs::pending::{Ticket, backend, modal};
use crate::dialogs::request::{FileDialogKind, Request};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

fn component(scope: &mut RenderScope) -> NodeHandle {
    scope.create_element("div")
}

/// A fake dialog that stays open until the test answers it.
fn fake() -> (
    backend::Guard,
    mpsc::Sender<Option<Vec<std::path::PathBuf>>>,
) {
    let (tx, rx) = mpsc::channel();
    let rx = Arc::new(Mutex::new(Some(rx)));
    let guard = backend::set(move |_| {
        let rx: mpsc::Receiver<_> = rx.lock().unwrap().take().expect("one dialog");
        Box::pin(async move { rx.recv().ok().flatten() })
    });
    (guard, tx)
}

#[test]
fn the_asking_window_ignores_input_until_its_dialog_answers() {
    rinch_core::mark_host_thread();
    let (_guard, tx) = fake();
    let mut runtime = RinchRuntime::new("t", 640, 480, component, &[]);
    runtime.main.app.mount_component(640.0, 480.0);
    let doc = runtime.main.app.doc_key();
    let (ticket, _pending) = Ticket::new(Request::new(FileDialogKind::PickFile));

    let press = PlatformEvent::MouseDown {
        x: 1.0,
        y: 1.0,
        button: rinch_platform::MouseButton::Left,
    };
    assert!(!runtime.file_dialog_holds_presses(WindowRole::Main));
    assert!(!runtime.file_dialog_holds(WindowRole::Main, &press));

    runtime.show_file_dialog(EventFor::Sender(Some(doc)), &ticket);
    assert!(modal::is_open(doc), "held while the dialog is up");
    assert!(ticket.request().is_none(), "shown");
    // What the shell asks before a press, and before any input reaches the
    // window's app.
    assert!(runtime.file_dialog_holds_presses(WindowRole::Main));
    assert!(runtime.file_dialog_holds(WindowRole::Main, &press));

    tx.send(None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while modal::is_open(doc) {
        assert!(Instant::now() < deadline, "the answer never came back");
        std::thread::sleep(Duration::from_millis(1));
        rinch_core::drain_main_callbacks();
    }
    assert!(!runtime.file_dialog_holds_presses(WindowRole::Main));
    assert!(!runtime.file_dialog_holds(WindowRole::Main, &press));
}

#[test]
fn with_its_window_closed_a_dialog_holds_no_window() {
    rinch_core::mark_host_thread();
    let (_guard, tx) = fake();
    let mut runtime = RinchRuntime::new("t", 640, 480, component, &[]);
    runtime.main.app.mount_component(640.0, 480.0);
    let doc = runtime.main.app.doc_key();
    runtime.main_closed = true;
    let (ticket, _pending) = Ticket::new(Request::new(FileDialogKind::SaveFile));

    runtime.show_file_dialog(EventFor::Sender(None), &ticket);
    assert!(ticket.request().is_none(), "shown all the same");
    assert!(!modal::is_open(doc));
    tx.send(None).unwrap();
}

/// A real press, as winit sends it, reaches the app only while no dialog the
/// window parented is open: the shell's press path hands the app its
/// `MouseDown` itself, not through `dispatch_event`.
#[test]
fn a_winit_press_or_pinch_on_a_held_window_runs_no_handler() {
    use std::cell::Cell;
    use std::rc::Rc;
    use winit::event::{ButtonSource, ElementState, MouseButton as WinitButton};

    rinch_core::mark_host_thread();
    let (_guard, tx) = fake();
    let clicks = Rc::new(Cell::new(0u32));
    let clicks_in = clicks.clone();
    let wheels = Rc::new(Cell::new(0u32));
    let wheels_in = wheels.clone();
    let mut runtime = RinchRuntime::new(
        "t",
        640,
        480,
        move |scope: &mut RenderScope| {
            let button = scope.create_element("button");
            button.set_attribute("style", "display: block; width: 200px; height: 100px");
            let rid = scope.register_handler(move || clicks_in.set(clicks_in.get() + 1));
            button.set_attribute("data-rid", &rid.0.to_string());
            let wheel =
                rinch_core::events::register_wheel_handler(rinch_core::events::WheelCallback::new(
                    move |_w: &rinch_core::events::WheelEvent| {
                        wheels_in.set(wheels_in.get() + 1);
                        true
                    },
                ));
            button.set_attribute("data-onwheel", &wheel.0.to_string());
            button
        },
        &[],
    );
    runtime.main.app.mount_component(640.0, 480.0);
    runtime.main.app.resolve_and_repaint(640.0, 480.0);
    runtime.main.app.cursor_pos = Some((50.0, 50.0));
    let doc = runtime.main.app.doc_key();
    let event_loop = super::layer_drain_2829_tests::NoOsLoop;
    // A trackpad pinch, which the shell offers the app as a Ctrl wheel.
    let pinch = |runtime: &mut RinchRuntime| {
        runtime.window_event_for(
            WindowRole::Main,
            &event_loop,
            WindowEvent::PinchGesture {
                device_id: None,
                delta: 0.25,
                phase: winit::event::TouchPhase::Moved,
            },
        );
    };
    let click = |runtime: &mut RinchRuntime| {
        for state in [ElementState::Pressed, ElementState::Released] {
            runtime.window_event_for(
                WindowRole::Main,
                &event_loop,
                WindowEvent::PointerButton {
                    device_id: None,
                    state,
                    position: (50.0, 50.0).into(),
                    primary: true,
                    button: ButtonSource::Mouse(WinitButton::Left),
                    is_macos_activation_click: false,
                },
            );
        }
    };

    // Positive control: the press reaches the button.
    click(&mut runtime);
    assert_eq!(clicks.get(), 1, "an unheld window's press runs its handler");
    pinch(&mut runtime);
    assert_eq!(wheels.get(), 1, "and its pinch reaches onwheel");

    let (ticket, _pending) = Ticket::new(Request::new(FileDialogKind::PickFile));
    runtime.show_file_dialog(EventFor::Sender(Some(doc)), &ticket);
    click(&mut runtime);
    assert_eq!(clicks.get(), 1, "a held window's press runs nothing");
    pinch(&mut runtime);
    assert_eq!(wheels.get(), 1, "nor its pinch");

    tx.send(None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while modal::is_open(doc) {
        assert!(Instant::now() < deadline, "the answer never came back");
        std::thread::sleep(Duration::from_millis(1));
        rinch_core::drain_main_callbacks();
    }
    click(&mut runtime);
    assert_eq!(clicks.get(), 2, "its input is back once the dialog answers");
    pinch(&mut runtime);
    assert_eq!(wheels.get(), 2);
}

/// A menu shortcut is matched on the key-down before it would reach
/// `dispatch_event`, so a held window must refuse the key-down first: Ctrl+O
/// on a window whose Open dialog is up opens no second one.
#[test]
fn a_menu_shortcut_on_a_held_window_runs_nothing() {
    use std::cell::Cell;
    use std::rc::Rc;
    use winit::event::KeyEvent;
    use winit::keyboard::{Key, KeyCode as WK, KeyLocation, ModifiersState, PhysicalKey, SmolStr};

    rinch_core::mark_host_thread();
    let (_guard, tx) = fake();
    let opened = Rc::new(Cell::new(0u32));
    let opened_in = opened.clone();
    let menu = crate::menu::Menu::new().item(
        crate::menu::MenuItem::new("Open…")
            .shortcut("Ctrl+O")
            .on_click(move || opened_in.set(opened_in.get() + 1)),
    );
    let _chords = crate::menu::register_menu_shortcuts(&[("File", &menu)]);
    let mut runtime = RinchRuntime::new("t", 640, 480, component, &[]);
    runtime.main.app.mount_component(640.0, 480.0);
    let doc = runtime.main.app.doc_key();
    let event_loop = super::layer_drain_2829_tests::NoOsLoop;
    runtime.window_event_for(
        WindowRole::Main,
        &event_loop,
        WindowEvent::ModifiersChanged(ModifiersState::CONTROL.into()),
    );
    let ctrl_o = |runtime: &mut RinchRuntime| {
        for state in [ElementState::Pressed, ElementState::Released] {
            let pressed = state == ElementState::Pressed;
            let event = KeyEvent {
                physical_key: PhysicalKey::Code(WK::KeyO),
                logical_key: Key::Character(SmolStr::new("o")),
                text: None,
                location: KeyLocation::Standard,
                state,
                repeat: false,
                text_with_all_modifiers: pressed.then(|| SmolStr::new("\u{f}")),
                key_without_modifiers: Key::Character(SmolStr::new("o")),
            };
            runtime.window_event_for(
                WindowRole::Main,
                &event_loop,
                WindowEvent::KeyboardInput {
                    device_id: None,
                    event,
                    is_synthetic: false,
                },
            );
        }
    };

    // Positive control: the chord runs its item.
    ctrl_o(&mut runtime);
    assert_eq!(opened.get(), 1, "an unheld window's Ctrl+O runs Open");

    let (ticket, _pending) = Ticket::new(Request::new(FileDialogKind::PickFile));
    runtime.show_file_dialog(EventFor::Sender(Some(doc)), &ticket);
    ctrl_o(&mut runtime);
    assert_eq!(opened.get(), 1, "a held window's Ctrl+O runs nothing");

    tx.send(None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while modal::is_open(doc) {
        assert!(Instant::now() < deadline, "the answer never came back");
        std::thread::sleep(Duration::from_millis(1));
        rinch_core::drain_main_callbacks();
    }
    ctrl_o(&mut runtime);
    assert_eq!(
        opened.get(),
        2,
        "the chord works again once the dialog answers"
    );
}
