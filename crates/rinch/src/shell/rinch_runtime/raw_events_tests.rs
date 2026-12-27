//! Raw surface input through the shell, as winit drives it (#3893): the exact
//! stream the handler hears, and what the interface and the surface's
//! ordinary handler still do with the same events. The rules themselves are
//! the router's (`raw_input/tests`).
//!
//! The page is 800x600. The surface is (100,50)-(500,350), with a button over
//! it at (300,200)-(360,240); a second box takes the focus elsewhere.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use rinch_core::{Component, Signal};
use winit::event::{
    ButtonSource, DeviceEvent, ElementState, FingerId, Force, KeyEvent, MouseButton as WinitButton,
    PointerKind, PointerSource,
};
use winit::keyboard::{Key, KeyCode as WK, KeyLocation, NamedKey, PhysicalKey, SmolStr};

mod around;
mod two_threads;

use super::layer_drain_2829_tests::NoOsLoop;
use super::*;
use crate::raw_input::tests::say;
use crate::raw_input::{RawInput, RawInputControl, RawInputOptions, RawKeys};
use crate::render_surface::{
    RenderSurface, RenderSurfaceHandle, SurfaceEvent, create_render_surface,
};

const ON: (f64, f64) = (110.0, 70.0);
const BUTTON: (f64, f64) = (320.0, 220.0);
const OFF: (f64, f64) = (600.0, 500.0);

struct Page {
    rt: RinchRuntime,
    surface: RenderSurfaceHandle,
    shown: Signal<bool>,
    clicks: Rc<Cell<u32>>,
    button: Rc<RefCell<Option<NodeHandle>>>,
    raw: Arc<Mutex<Vec<String>>>,
    ordinary: Rc<RefCell<Vec<SurfaceEvent>>>,
    /// Where the event thread routes the input.
    remote: Option<two_threads::Remote>,
}

fn page() -> Page {
    rinch_core::mark_host_thread();
    crate::window::set_pointer_lock_host(None);
    let surface = create_render_surface();
    let shown = Signal::new(true);
    let clicks = Rc::new(Cell::new(0));
    let (s, c) = (surface.clone(), clicks.clone());
    let button: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
    let made = button.clone();
    let mut rt = RinchRuntime::new(
        "t",
        800,
        600,
        move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let surface = s.clone();
            rinch_core::show_dom(
                scope,
                &root,
                move || shown.get(),
                move |scope| {
                    let holder = scope.create_element("div");
                    holder.set_attribute(
                        "style",
                        "position: absolute; left: 100px; top: 50px; width: 400px; height: 300px",
                    );
                    let surface = RenderSurface {
                        surface: Some(surface.clone()),
                    };
                    holder.append_child(&surface.render(scope, &[]));
                    holder
                },
                None::<fn(&mut RenderScope) -> NodeHandle>,
            );
            let button = scope.create_element("div");
            button.set_attribute(
                "style",
                "position: absolute; left: 300px; top: 200px; width: 60px; height: 40px",
            );
            let c = c.clone();
            let rid = scope.register_handler(move || c.set(c.get() + 1));
            button.set_attribute("data-rid", &rid.0.to_string());
            // A right press closes it and asks for the press again, as an
            // open context menu's overlay does.
            let overlay = button.clone();
            let rid = scope.register_handler(move || {
                overlay.set_style("display", "none");
                rinch_core::events::repeat_press();
            });
            button.set_attribute("data-oncontextmenu", &rid.0.to_string());
            root.append_child(&button);
            *made.borrow_mut() = Some(button);
            around::append_neighbours(scope, &root);
            root
        },
        &[],
    );
    rt.main.app.mount_component(800.0, 600.0);
    rt.main.app.resolve_and_repaint(800.0, 600.0);
    // What the first painted frame tells it.
    crate::render_surface::update_layout_size_by_id(surface.id(), 400, 300);
    let ordinary = Rc::new(RefCell::new(Vec::new()));
    let o = ordinary.clone();
    surface.set_event_handler(move |e| o.borrow_mut().push(e));
    let mut page = Page {
        rt,
        surface,
        shown,
        clicks,
        button,
        raw: Arc::default(),
        ordinary,
        remote: None,
    };
    two_threads::set_up(&mut page);
    page.event(WindowEvent::Focused(true));
    page
}

impl Page {
    fn listen(&mut self, options: RawInputOptions) -> RawInputControl {
        let raw = self.raw.clone();
        self.surface.set_raw_input_handler(options, move |input| {
            raw.lock().unwrap().push(say(1, input)[2..].to_string());
        })
    }

    fn event(&mut self, event: WindowEvent) {
        if self.remote.is_some() {
            self.relay(event);
        } else {
            self.rt.window_event_for(WindowRole::Main, &NoOsLoop, event);
        }
    }

    /// The loop's turn ends: moves and motion are flushed to the interface.
    fn turn(&mut self) {
        self.rt.about_to_wait(&NoOsLoop);
        if self.remote.is_some() {
            self.publish();
        }
    }

    fn moved(&mut self, (x, y): (f64, f64)) {
        self.event(WindowEvent::PointerMoved {
            device_id: None,
            position: (x, y).into(),
            primary: true,
            source: PointerSource::Mouse,
        });
    }

    fn button(&mut self, state: ElementState, at: (f64, f64)) {
        self.button_of(WinitButton::Left, state, at);
    }

    fn button_of(&mut self, button: WinitButton, state: ElementState, (x, y): (f64, f64)) {
        self.event(WindowEvent::PointerButton {
            device_id: None,
            state,
            position: (x, y).into(),
            primary: true,
            button: ButtonSource::Mouse(button),
            is_macos_activation_click: false,
        });
    }

    fn click(&mut self, at: (f64, f64)) {
        self.moved(at);
        self.button(ElementState::Pressed, at);
        self.button(ElementState::Released, at);
    }

    fn key(&mut self, code: WK, key: Key, state: ElementState, repeat: bool) {
        let text = match &key {
            Key::Character(c) if state == ElementState::Pressed => Some(c.clone()),
            _ => None,
        };
        self.event(WindowEvent::KeyboardInput {
            device_id: None,
            event: KeyEvent {
                physical_key: PhysicalKey::Code(code),
                logical_key: key.clone(),
                text: text.clone(),
                location: KeyLocation::Standard,
                state,
                repeat,
                text_with_all_modifiers: text,
                key_without_modifiers: key,
            },
            is_synthetic: false,
        });
    }

    fn w(&mut self, state: ElementState, repeat: bool) {
        self.key(WK::KeyW, Key::Character(SmolStr::new("w")), state, repeat);
    }

    fn ctrl(&mut self, down: bool) {
        use winit::keyboard::{ModifiersKeys, ModifiersState};
        let state = if down {
            ModifiersState::CONTROL
        } else {
            ModifiersState::empty()
        };
        self.event(WindowEvent::ModifiersChanged(winit::event::Modifiers::new(
            state,
            ModifiersKeys::empty(),
        )));
    }

    fn motion(&mut self, dx: f64, dy: f64) {
        let event = DeviceEvent::PointerMotion { delta: (dx, dy) };
        if self.remote.is_some() {
            self.relay_motion(dx, dy);
        }
        self.rt.main.note_device_event(&event);
    }

    fn heard(&self) -> Vec<String> {
        std::mem::take(&mut *self.raw.lock().unwrap())
    }

    #[track_caller]
    fn expect(&self, want: &[&str]) {
        assert_eq!(self.heard(), want);
    }

    #[track_caller]
    fn ordinary_heard_nothing(&self) {
        let heard = self.ordinary.borrow();
        assert!(heard.is_empty(), "the ordinary handler heard {heard:?}");
    }
}

use ElementState::{Pressed, Released};

fn exclusive() -> RawInputOptions {
    RawInputOptions {
        keys: RawKeys::Exclusive,
        ..RawInputOptions::default()
    }
}

/// Every move as it comes, though the interface gets one a turn; the press
/// brings the keyboard; the ordinary handler hears none of it.
#[test]
fn a_press_and_its_moves_are_raw_and_not_ordinary() {
    let mut p = page();
    p.listen(RawInputOptions::default());
    p.moved(ON);
    p.moved((111.0, 72.0));
    p.moved((113.0, 71.0));
    // Before the turn ends: nothing was waited for.
    p.expect(&[
        "resized 400x300@1",
        "Entered",
        "move 10,20",
        "move 11,22",
        "move 13,21",
    ]);
    p.turn();
    p.button(Pressed, (113.0, 71.0));
    p.w(Pressed, false);
    p.w(Pressed, true);
    p.w(Released, false);
    p.event(WindowEvent::MouseWheel {
        device_id: None,
        delta: winit::event::MouseScrollDelta::LineDelta(0.0, -1.0),
        phase: winit::event::TouchPhase::Moved,
        source: winit::event::ScrollSource::Unknown,
    });
    p.moved(OFF);
    p.button(Released, OFF);
    p.turn();
    p.expect(&[
        "KeyboardGained",
        "down Left 13,21",
        "keydown KeyW",
        "keyrepeat KeyW",
        "keyup KeyW",
        "wheel 0,40 at 13,21",
        "move 500,450",
        "up Left 500,450",
        "Left",
    ]);
    p.ordinary_heard_nothing();
    assert_eq!(
        p.rt.main.app.focus_target,
        crate::app::FocusTarget::Surface(p.surface.id()),
        "the interface agrees"
    );
}

/// The control: with no raw handler the ordinary one hears the same input,
/// and so it does the keys of a raw one that wants none.
#[test]
fn without_a_raw_handler_nothing_changes() {
    let keys = |events: &[SurfaceEvent]| {
        let is_key = |e: &&SurfaceEvent| {
            matches!(
                e,
                SurfaceEvent::KeyDown(_) | SurfaceEvent::KeyUp(_) | SurfaceEvent::FocusGained
            )
        };
        (events.iter().filter(is_key).count(), events.len())
    };
    let mut p = page();
    p.click(ON);
    p.w(Pressed, false);
    p.w(Released, false);
    p.turn();
    let (k, all) = keys(&p.ordinary.borrow());
    assert_eq!(k, 3);
    assert!(all > 6, "{:?}", p.ordinary.borrow());

    let mut p = page();
    p.listen(RawInputOptions {
        keys: RawKeys::None,
        ..RawInputOptions::default()
    });
    p.click(ON);
    p.w(Pressed, false);
    p.w(Released, false);
    p.turn();
    let (k, _) = keys(&p.ordinary.borrow());
    assert_eq!(k, 3);
    let pointer = |e: &SurfaceEvent| {
        matches!(
            e,
            SurfaceEvent::MouseDown { .. }
                | SurfaceEvent::MouseUp { .. }
                | SurfaceEvent::MouseMove { .. }
                | SurfaceEvent::MouseEnter { .. }
        )
    };
    assert!(!p.ordinary.borrow().iter().any(pointer));
    assert_eq!(
        p.heard()[1..],
        ["Entered", "move 10,20", "down Left 10,20", "up Left 10,20"]
    );
}

/// A press on the button over the surface is the interface's: it is clicked,
/// and the surface loses the keyboard before the click runs.
#[test]
fn a_button_over_the_surface_is_a_hole() {
    let mut p = page();
    p.listen(RawInputOptions::default());
    p.click(ON);
    p.heard();
    p.moved(BUTTON);
    p.button(Pressed, BUTTON);
    p.expect(&["Left", "KeyboardLost"]);
    p.button(Released, BUTTON);
    p.turn();
    p.expect(&[]);
    assert_eq!(p.clicks.get(), 1);
    p.w(Pressed, false);
    p.expect(&[]);
}

/// Where the mouse was when the last raw surface went is not where the next
/// one finds it.
#[test]
fn a_surface_shown_again_does_not_find_an_old_mouse() {
    let mut p = page();
    p.listen(RawInputOptions::default());
    p.moved(ON);
    p.button(Pressed, ON);
    p.shown.set(false);
    p.turn();
    p.button(Released, ON);
    p.moved(OFF);
    p.heard();
    p.shown.set(true);
    p.turn();
    p.rt.main.app.resolve_and_repaint(800.0, 600.0);
    p.turn();
    let heard = p.heard();
    assert!(!heard.contains(&"Entered".into()), "{heard:?}");
}

/// Shared keys go to the menu and the listeners too; exclusive ones to
/// neither, down, repeated or up.
#[test]
fn exclusive_keys_run_no_shortcut_and_no_listener() {
    for (options, ran) in [(RawInputOptions::default(), true), (exclusive(), false)] {
        let mut p = page();
        p.listen(options);
        let (chosen, listened) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (c, l) = (chosen.clone(), listened.clone());
        let menu = crate::menu::Menu::new().item(
            crate::menu::MenuItem::new("Join")
                .shortcut("Ctrl+J")
                .on_click(move || c.set(c.get() + 1)),
        );
        let _chords = crate::menu::register_menu_shortcuts(&[("File", &menu)]);
        rinch_core::events::set_keyboard_interceptor(move |_| {
            l.set(l.get() + 1);
            false
        });
        p.click(ON);
        p.heard();
        p.ctrl(true);
        p.key(WK::KeyJ, Key::Character(SmolStr::new("j")), Pressed, false);
        p.key(WK::KeyJ, Key::Character(SmolStr::new("j")), Released, false);
        p.ctrl(false);
        p.w(Pressed, false);
        p.w(Pressed, true);
        p.w(Released, false);
        assert_eq!(chosen.get() > 0, ran, "the menu's Ctrl+J");
        assert_eq!(listened.get() > 0, ran, "the key listener");
        p.expect(&[
            "keydown KeyJ",
            "keyup KeyJ",
            "keydown KeyW",
            "keyrepeat KeyW",
            "keyup KeyW",
        ]);
        p.ordinary_heard_nothing();
        rinch_core::events::clear_keyboard_interceptor();
    }
}

#[test]
fn a_blur_with_a_key_and_a_button_down_releases_both() {
    let mut p = page();
    p.listen(exclusive());
    p.moved(ON);
    p.button(Pressed, ON);
    p.w(Pressed, false);
    p.heard();
    p.event(WindowEvent::Focused(false));
    p.expect(&["up Left 10,20", "keyup KeyW", "KeyboardLost"]);
    p.turn();
    p.expect(&[]);
    p.event(WindowEvent::Focused(true));
    p.expect(&["KeyboardGained"]);
    p.ordinary_heard_nothing();
}

/// The lock, asked for from the handler as a game does, taken after the
/// interface had the press; every device step raw; Escape ends it.
#[test]
fn a_lock_taken_from_the_handler_brings_each_motion() {
    let mut p = page();
    let host = p.lock_host();
    let raw = p.raw.clone();
    let control: Arc<Mutex<Option<RawInputControl>>> = Arc::default();
    let mine = control.clone();
    let c = p.surface.set_raw_input_handler(exclusive(), move |input| {
        raw.lock().unwrap().push(say(1, input)[2..].to_string());
        if matches!(
            input,
            crate::raw_input::RawInput::Button { pressed: true, .. }
        ) {
            mine.lock().unwrap().as_ref().unwrap().request_lock();
        }
    });
    *control.lock().unwrap() = Some(c);
    p.click(ON);
    assert_eq!(host.locks(), 1);
    p.heard();
    for (dx, dy) in [(3.0, -1.0), (0.5, 2.25), (-10.0, 0.0)] {
        p.motion(dx, dy);
    }
    p.expect(&["motion 3,-1", "motion 0.5,2.25", "motion -10,0"]);
    p.turn();
    p.expect(&[]);
    p.key(WK::Escape, Key::Named(NamedKey::Escape), Pressed, false);
    p.key(WK::Escape, Key::Named(NamedKey::Escape), Released, false);
    p.expect(&["LockLost"]);
    assert_eq!(host.unlocks(), 1);
    assert_eq!(crate::window::pointer_lock(), None);
    p.motion(1.0, 1.0);
    p.turn();
    p.expect(&[]);
    p.ordinary_heard_nothing();
    crate::window::set_pointer_lock_host(None);
}

/// A control used on another thread: the wish is acted on at the loop's next
/// turn.
#[test]
fn a_control_on_another_thread_locks_and_releases() {
    let mut p = page();
    let host = p.lock_host();
    let control = p.listen(RawInputOptions::default());
    p.turn();
    p.heard();
    let there = control.clone();
    std::thread::spawn(move || there.request_lock())
        .join()
        .unwrap();
    if p.remote.is_none() {
        assert_eq!(host.locks(), 0, "not on that thread");
    }
    p.turn();
    p.expect(&["LockGained"]);
    std::thread::spawn(move || control.release_lock())
        .join()
        .unwrap();
    p.turn();
    p.expect(&["LockLost"]);
    crate::window::set_pointer_lock_host(None);
}

/// Unmounted with a press, a key and the lock held: told what it lost, and
/// the lock given back. Shown again, it hears again.
#[test]
fn a_surface_removed_with_the_press_and_the_lock() {
    let mut p = page();
    let host = p.lock_host();
    let control = p.listen(RawInputOptions::default());
    p.moved(ON);
    p.button(Pressed, ON);
    control.request_lock();
    p.w(Pressed, false);
    p.heard();
    p.shown.set(false);
    p.turn();
    p.expect(&[
        "up Left 10,20",
        "LockLost",
        "keyup KeyW",
        "KeyboardLost",
        "Left",
    ]);
    assert_eq!(host.unlocks(), 1);
    p.button(Released, ON);
    p.w(Released, false);
    p.click(ON);
    p.expect(&[]);
    p.shown.set(true);
    p.turn();
    p.rt.main.app.resolve_and_repaint(800.0, 600.0);
    p.click(ON);
    let heard = p.heard();
    let tail = &heard[heard.len() - 2..];
    assert_eq!(tail, ["down Left 10,20", "up Left 10,20"], "{heard:?}");
    crate::window::set_pointer_lock_host(None);
}

/// Taken off: the ordinary handler hears its events again, but not the
/// release of a press the raw one had.
#[test]
fn a_removed_handler_gives_the_events_back() {
    let mut p = page();
    let control = p.listen(RawInputOptions::default());
    p.moved(ON);
    p.button(Pressed, ON);
    p.heard();
    control.remove();
    p.button(Released, ON);
    p.turn();
    p.expect(&[]);
    p.ordinary_heard_nothing();
    p.button(Pressed, ON);
    p.w(Pressed, false);
    let ordinary = p.ordinary.borrow();
    let down = |e: &SurfaceEvent| matches!(e, SurfaceEvent::MouseDown { .. });
    let key = |e: &SurfaceEvent| matches!(e, SurfaceEvent::KeyDown(_));
    assert!(
        ordinary.iter().any(down) && ordinary.iter().any(key),
        "{ordinary:?}"
    );
}

#[test]
fn a_finger_is_a_touch_and_not_a_button() {
    let mut p = page();
    p.listen(RawInputOptions::default());
    p.turn();
    p.heard();
    let finger = FingerId::from_raw(3);
    let force = Some(Force::Normalized(0.25));
    let button = |state| WindowEvent::PointerButton {
        device_id: None,
        state,
        position: ON.into(),
        primary: true,
        button: ButtonSource::Touch {
            finger_id: finger,
            force,
        },
        is_macos_activation_click: false,
    };
    let moved = |to: (f64, f64)| WindowEvent::PointerMoved {
        device_id: None,
        position: to.into(),
        primary: true,
        source: PointerSource::Touch {
            finger_id: finger,
            force,
        },
    };
    p.event(button(Pressed));
    p.event(moved((120.0, 70.0)));
    p.event(moved((130.0, 70.0)));
    p.event(WindowEvent::PointerLeft {
        device_id: None,
        position: Some(ON.into()),
        primary: true,
        kind: PointerKind::Touch(finger),
    });
    p.turn();
    let id = TOUCH_POINTER_BASE + 3;
    p.expect(&[
        "KeyboardGained",
        &format!("touch {id} Started 10,20"),
        &format!("touch {id} Moved 20,20"),
        &format!("touch {id} Moved 30,20"),
        &format!("touch {id} Cancelled 30,20"),
    ]);
    p.ordinary_heard_nothing();
}

/// An exclusive key whose release went to another window (Alt+Tab) does not
/// keep a handler that is taken off.
#[test]
fn a_key_lost_to_a_blur_does_not_keep_a_removed_handler() {
    let mut p = page();
    let control = p.listen(exclusive());
    p.click(ON);
    p.w(Pressed, false);
    p.event(WindowEvent::Focused(false));
    p.event(WindowEvent::Focused(true));
    control.remove();
    p.turn();
    p.heard();
    p.click(ON);
    p.w(Pressed, false);
    p.expect(&[]);
    let ordinary = p.ordinary.borrow();
    for want in ["MouseDown", "KeyDown"] {
        let heard = ordinary.iter().any(|e| format!("{e:?}").starts_with(want));
        assert!(heard, "{want}: {ordinary:?}");
    }
}

/// Composed text is the interface's: the stream has no word for it.
#[test]
fn composition_is_not_in_the_stream() {
    let mut p = page();
    p.listen(exclusive());
    p.click(ON);
    p.heard();
    for ime in [
        winit::event::Ime::Enabled,
        winit::event::Ime::Preedit("か".into(), None),
        winit::event::Ime::Commit("課".into()),
    ] {
        p.event(WindowEvent::Ime(ime));
    }
    p.turn();
    p.expect(&[]);
}

/// Text without a key (an on-screen keyboard's) leaves the modifiers as they
/// are.
#[test]
fn injected_text_keeps_the_modifiers() {
    let mut p = page();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    p.surface
        .set_raw_input_handler(RawInputOptions::default(), move |input| match input {
            RawInput::Key { modifiers, .. } | RawInput::Button { modifiers, .. } => {
                log.lock().unwrap().push(modifiers.ctrl);
            }
            _ => {}
        });
    p.click(ON);
    p.ctrl(true);
    seen.lock().unwrap().clear();
    let packet = Key::Unidentified(winit::keyboard::NativeKey::Windows(0xE7));
    p.event(WindowEvent::KeyboardInput {
        device_id: None,
        event: KeyEvent {
            physical_key: PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Windows(0)),
            logical_key: packet.clone(),
            text: Some("x".into()),
            location: KeyLocation::Standard,
            state: Pressed,
            repeat: false,
            text_with_all_modifiers: Some("x".into()),
            key_without_modifiers: packet,
        },
        is_synthetic: false,
    });
    p.button(Pressed, ON);
    assert_eq!(*seen.lock().unwrap(), [true, true, true]);
}
