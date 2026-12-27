//! The same page with the event loop on another thread (#3893): this thread
//! is the interface's, and what the relay does with an event is done here.
//! The interface is stuck for as long as a test leaves its mail unread.

use super::*;
use crate::shell::event_host::raw::RawTold;
use crate::shell::event_host::test_host::{os_window, over_host_window};
use crate::shell::event_host::test_window::{Grabs, TestWindow};
use crate::shell::event_host::{EventSide, ask_event_thread};
use winit::window::Window;

over_host_window!(
    a_press_and_its_moves_are_raw_and_not_ordinary,
    without_a_raw_handler_nothing_changes,
    a_button_over_the_surface_is_a_hole,
    a_surface_shown_again_does_not_find_an_old_mouse,
    exclusive_keys_run_no_shortcut_and_no_listener,
    a_blur_with_a_key_and_a_button_down_releases_both,
    a_lock_taken_from_the_handler_brings_each_motion,
    a_control_on_another_thread_locks_and_releases,
    a_surface_removed_with_the_press_and_the_lock,
    a_removed_handler_gives_the_events_back,
    a_finger_is_a_touch_and_not_a_button,
    a_key_lost_to_a_blur_does_not_keep_a_removed_handler,
    composition_is_not_in_the_stream,
);

/// What the event thread owns of the page.
pub(super) struct Remote {
    window: Arc<dyn Window>,
    grabs: Arc<Mutex<Grabs>>,
}

/// Counts the grabs of the pointer, on one thread or two.
pub(super) enum LockHost {
    Here(Rc<RefCell<crate::pointer_lock::test_host::Log>>),
    There(Arc<Mutex<Grabs>>),
}

impl LockHost {
    pub(super) fn locks(&self) -> usize {
        match self {
            LockHost::Here(log) => log.borrow().locks.len(),
            LockHost::There(grabs) => grabs.lock().unwrap().locks,
        }
    }

    pub(super) fn unlocks(&self) -> usize {
        match self {
            LockHost::Here(log) => log.borrow().unlocks,
            LockHost::There(grabs) => grabs.lock().unwrap().unlocks,
        }
    }
}

/// The page's window, where a `TestHost` runs.
pub(super) fn set_up(page: &mut Page) {
    let grabs: Arc<Mutex<Grabs>> = Arc::default();
    let window = os_window(Box::new(TestWindow::that_grabs(grabs.clone())));
    let Some(id) = crate::shell::event_host::raw::routed_window(&*window) else {
        return;
    };
    crate::shell::pointer_lock::forget_changes();
    page.rt.main.app.route_raw_on_event_thread(id);
    page.remote = Some(Remote {
        window: window.into(),
        grabs,
    });
}

fn there<R: Send + 'static>(f: impl FnOnce(&mut EventSide<'_>) -> R + Send + 'static) -> R {
    ask_event_thread(f).expect("the event thread runs")
}

/// One event of the interface's mail.
struct Sent {
    before: Vec<RawTold>,
    event: WindowEvent,
    after: Vec<RawTold>,
}

impl Page {
    pub(super) fn lock_host(&mut self) -> LockHost {
        let Some(remote) = &self.remote else {
            let granted = Ok(Some(crate::window::PointerLockMode::Locked));
            return LockHost::Here(crate::pointer_lock::test_host::install(granted));
        };
        crate::window::set_pointer_lock_host(Some(Box::new(
            crate::shell::pointer_lock::WindowPointerLock {
                window: Arc::downgrade(&remote.window),
            },
        )));
        LockHost::There(remote.grabs.clone())
    }

    /// The relay has `event` and mails it; nothing here has read it.
    fn send(&self, event: WindowEvent) -> Sent {
        let id = self.remote.as_ref().unwrap().window.id();
        let (before, event, after) = there(move |side| {
            let before = side.raw_window_event(id, &event);
            (before, event, side.raw_settle())
        });
        Sent {
            before,
            event,
            after,
        }
    }

    fn told(&mut self, told: Vec<RawTold>) {
        for told in told {
            match told {
                RawTold::Mark(_, mark) => self.rt.raw_mark(WindowRole::Main, &NoOsLoop, mark),
                told => self.rt.raw_told(&NoOsLoop, told),
            }
        }
    }

    /// The interface gets to `sent`.
    fn read(&mut self, sent: Sent) {
        self.told(sent.before);
        self.rt
            .window_event_for(WindowRole::Main, &NoOsLoop, sent.event);
        self.told(sent.after);
    }

    /// The end of the interface's turn, and what the event thread answers.
    pub(super) fn publish(&mut self) {
        self.rt.publish_raw_input();
        let told = there(|side| side.raw_settle());
        self.told(told);
    }

    /// An event, with the interface at rest before and after it.
    pub(super) fn relay(&mut self, event: WindowEvent) {
        self.publish();
        let sent = self.send(event);
        self.read(sent);
        self.publish();
    }

    pub(super) fn relay_motion(&mut self, dx: f64, dy: f64) {
        there(move |side| side.raw_motion(dx, dy));
    }

    fn mouse(at: (f64, f64)) -> WindowEvent {
        WindowEvent::PointerMoved {
            device_id: None,
            position: at.into(),
            primary: true,
            source: PointerSource::Mouse,
        }
    }

    fn left(state: ElementState, at: (f64, f64)) -> WindowEvent {
        Self::press_of(WinitButton::Left, state, at)
    }

    fn press_of(button: WinitButton, state: ElementState, at: (f64, f64)) -> WindowEvent {
        WindowEvent::PointerButton {
            device_id: None,
            state,
            position: at.into(),
            primary: true,
            button: ButtonSource::Mouse(button),
            is_macos_activation_click: false,
        }
    }

    fn a_key(code: WK, key: Key, state: ElementState) -> WindowEvent {
        WindowEvent::KeyboardInput {
            device_id: None,
            event: KeyEvent {
                physical_key: PhysicalKey::Code(code),
                logical_key: key.clone(),
                text: None,
                location: KeyLocation::Standard,
                state,
                repeat: false,
                text_with_all_modifiers: None,
                key_without_modifiers: key,
            },
            is_synthetic: false,
        }
    }

    fn escape(state: ElementState) -> WindowEvent {
        Self::a_key(WK::Escape, Key::Named(NamedKey::Escape), state)
    }
}

fn two_threads() -> (crate::shell::event_host::test_host::TestHost, Page) {
    let host = crate::shell::event_host::test_host::TestHost::start();
    (host, page())
}

/// The keyboard moves with a press while the interface is behind, and its
/// older facts, a resize's say, do not take it back.
#[test]
fn facts_older_than_a_press_do_not_move_the_keyboard() {
    let (_host, mut p) = two_threads();
    let _c = p.listen(exclusive());
    p.turn();
    p.heard();
    let moved = p.send(Page::mouse(ON));
    let press = p.send(Page::left(Pressed, ON));
    p.expect(&["Entered", "move 10,20", "KeyboardGained", "down Left 10,20"]);
    // Published without the press: its focus is still nobody's.
    crate::render_surface::update_layout_size_by_id(p.surface.id(), 200, 100);
    p.publish();
    let heard = p.heard();
    assert!(
        heard.len() == 1 && heard[0].starts_with("resized 200x100"),
        "{heard:?}"
    );
    p.read(moved);
    p.read(press);
    p.publish();
    p.expect(&[]);
    // The interface moves the focus away, and is believed again.
    p.rt.main
        .app
        .set_focus_target(crate::app::FocusTarget::None);
    p.publish();
    p.expect(&["KeyboardLost"]);
}

/// A handler taken off while its events wait: the surface's ordinary handler
/// does not hear them a second time, and hears the next.
#[test]
fn a_handler_taken_off_while_events_wait() {
    let (_host, mut p) = two_threads();
    let control = p.listen(RawInputOptions::default());
    p.turn();
    let waiting = [
        p.send(Page::mouse(ON)),
        p.send(Page::left(Pressed, ON)),
        p.send(Page::left(Released, ON)),
    ];
    control.remove();
    for sent in waiting {
        p.read(sent);
    }
    p.ordinary_heard_nothing();
    p.publish();
    p.click(ON);
    assert!(
        p.ordinary
            .borrow()
            .iter()
            .any(|e| matches!(e, SurfaceEvent::MouseDown { .. }))
    );
}

/// The other way round: a handler set while events wait does not hear them,
/// so the ordinary one still does.
#[test]
fn a_handler_set_while_events_wait() {
    let (_host, mut p) = two_threads();
    p.turn();
    let waiting = [
        p.send(Page::mouse(ON)),
        p.send(Page::left(Pressed, ON)),
        p.send(Page::left(Released, ON)),
    ];
    let _c = p.listen(RawInputOptions::default());
    for sent in waiting {
        p.read(sent);
    }
    let presses = |p: &Page| {
        p.ordinary
            .borrow()
            .iter()
            .filter(|e| matches!(e, SurfaceEvent::MouseDown { .. }))
            .count()
    };
    assert_eq!(presses(&p), 1);
    assert!(!p.heard().iter().any(|e| e.starts_with("down")));
    p.click(ON);
    assert_eq!(presses(&p), 1);
    assert!(p.heard().iter().any(|e| e.starts_with("down")));
}

/// The surface goes while a press on it waits: what takes its place is not
/// pressed too.
#[test]
fn a_surface_that_goes_under_a_waiting_press() {
    let (_host, mut p) = two_threads();
    let _c = p.listen(RawInputOptions::default());
    p.turn();
    p.heard();
    let waiting = [p.send(Page::mouse(ON)), p.send(Page::left(Pressed, ON))];
    p.shown.set(false);
    p.rt.main.app.resolve_and_repaint(800.0, 600.0);
    p.publish();
    let heard = p.heard();
    assert!(heard.iter().any(|e| e.starts_with("up Left")), "{heard:?}");
    for sent in waiting {
        p.read(sent);
    }
    p.publish();
    p.expect(&[]);
    p.ordinary_heard_nothing();
}

/// The surface moves away and the button is what the late press now finds:
/// the button is not clicked, and the surface has the focus the press gave
/// it.
#[test]
fn a_button_found_under_a_waiting_press_is_not_clicked() {
    let (_host, mut p) = two_threads();
    let _c = p.listen(RawInputOptions::default());
    p.turn();
    let at = (290.0, 220.0);
    let waiting = [
        p.send(Page::mouse(at)),
        p.send(Page::left(Pressed, at)),
        p.send(Page::left(Released, at)),
    ];
    p.button
        .borrow()
        .as_ref()
        .unwrap()
        .set_style("left", "280px");
    p.rt.main.app.resolve_and_repaint(800.0, 600.0);
    for sent in waiting {
        p.read(sent);
    }
    assert_eq!(p.clicks.get(), 0);
    let id = p.surface.id();
    assert!(matches!(p.rt.main.app.focus_target, crate::app::FocusTarget::Surface(s) if s == id));
    // A press made since is the button's.
    p.publish();
    p.click(at);
    assert_eq!(p.clicks.get(), 1);
}

/// Escape and a blur end the lock while the interface is behind, and it
/// reads of both without ending the lock taken after them.
#[test]
fn a_lock_ends_while_the_interface_is_stuck() {
    for blur in [false, true] {
        let (_host, mut p) = two_threads();
        let host = p.lock_host();
        let control = p.listen(exclusive());
        p.click(ON);
        control.request_lock();
        p.publish();
        assert_eq!(host.locks(), 1);
        assert!(crate::window::pointer_lock().is_some());
        p.heard();
        let waiting = if blur {
            vec![
                p.send(WindowEvent::Focused(false)),
                p.send(WindowEvent::Focused(true)),
            ]
        } else {
            vec![
                p.send(Page::escape(Pressed)),
                p.send(Page::escape(Released)),
            ]
        };
        assert_eq!(host.unlocks(), 1, "given back at once");
        assert_eq!(p.heard()[0], "LockLost", "blur: {blur}");
        // A lock of the interface's own, newer than what waits.
        p.surface.request_pointer_lock().unwrap();
        assert_eq!(host.locks(), 2);
        for sent in waiting {
            p.read(sent);
        }
        p.publish();
        assert!(crate::window::pointer_lock().is_some(), "blur: {blur}");
        assert_eq!(host.unlocks(), 1);
        crate::window::exit_pointer_lock();
        p.publish();
        assert_eq!(host.unlocks(), 2);
        crate::window::set_pointer_lock_host(None);
    }
}

/// An Escape that ended a lock closes nothing in the interface, which had not
/// heard of the lock yet.
#[test]
fn a_lock_taken_and_ended_before_the_interface_looks() {
    let (_host, mut p) = two_threads();
    let host = p.lock_host();
    let control = p.listen(RawInputOptions::default());
    p.click(ON);
    let keys = Rc::new(Cell::new(0));
    let k = keys.clone();
    p.surface.set_key_handler(move |_| {
        k.set(k.get() + 1);
        false
    });
    control.request_lock();
    let waiting = [
        p.send(Page::mouse(ON)),
        p.send(Page::escape(Pressed)),
        p.send(Page::escape(Released)),
    ];
    assert_eq!((host.locks(), host.unlocks()), (1, 1));
    for sent in waiting {
        p.read(sent);
    }
    assert_eq!(keys.get(), 0);
    assert_eq!(crate::window::pointer_lock(), None);
    crate::window::set_pointer_lock_host(None);
}

/// Everything is heard, in order, while the interface reads nothing at all.
#[test]
fn a_stuck_interface_holds_up_no_event() {
    let (_host, mut p) = two_threads();
    let _c = p.listen(exclusive());
    p.turn();
    p.click(ON);
    p.heard();
    let mut waiting = Vec::new();
    let mut want = Vec::new();
    for i in 0..200 {
        let x = 110.0 + f64::from(i);
        waiting.push(p.send(Page::mouse((x, 70.0))));
        want.push(format!("move {},20", x - 100.0));
        if i % 10 == 0 {
            let button = format!("Left {},20", x - 100.0);
            for (state, press, key) in [(Pressed, "down", "KeyW down"), (Released, "up", "KeyW up")]
            {
                waiting.push(p.send(Page::left(state, (x, 70.0))));
                want.push(format!("{press} {button}"));
                waiting.push(p.send(Page::a_key(WK::KeyW, Key::Character("w".into()), state)));
                want.push(key.to_string());
            }
        }
    }
    let heard = p.heard();
    assert_eq!(heard.len(), want.len());
    for (heard, want) in heard.iter().zip(&want) {
        if want.starts_with("KeyW") {
            assert!(heard.contains("KeyW"), "{heard} for {want}");
        } else {
            assert_eq!(heard, want);
        }
    }
    // Then the interface catches up, and nothing is heard twice.
    for sent in waiting {
        p.read(sent);
    }
    p.publish();
    p.expect(&[]);
    p.ordinary_heard_nothing();
}

/// A press that would go on past the overlay it closed, once its button has
/// come up already: the surface would never hear the release.
#[test]
fn a_press_repeated_after_its_release_is_not_heard() {
    let (_host, mut p) = two_threads();
    let _c = p.listen(RawInputOptions::default());
    p.turn();
    let waiting = [
        p.send(Page::mouse(BUTTON)),
        p.send(Page::press_of(WinitButton::Right, Pressed, BUTTON)),
        p.send(Page::press_of(WinitButton::Right, Released, BUTTON)),
    ];
    for sent in waiting {
        p.read(sent);
    }
    p.publish();
    let heard = p.heard();
    assert!(!heard.iter().any(|e| e.starts_with("down")), "{heard:?}");
}

/// The interface believes a release was missed, having yet to read of the
/// press that followed it: that one goes on.
#[test]
fn a_late_missed_release_does_not_end_a_newer_press() {
    let (_host, mut p) = two_threads();
    let _c = p.listen(RawInputOptions::default());
    p.turn();
    p.click(ON);
    p.heard();
    let press = p.send(Page::left(Pressed, ON));
    let cancel = PlatformEvent::PointerCancel;
    p.rt.main.app.handle_event(cancel, (800, 600), 1.0);
    p.expect(&["down Left 10,20"]);
    p.read(press);
    p.publish();
    let cancel = PlatformEvent::PointerCancel;
    p.rt.main.app.handle_event(cancel, (800, 600), 1.0);
    p.expect(&["up Left 10,20"]);
}

/// The window goes with a key, a button and the lock held.
#[test]
fn a_window_that_goes_tells_what_was_held() {
    let (_host, mut p) = two_threads();
    let host = p.lock_host();
    let control = p.listen(exclusive());
    p.moved(ON);
    p.button(Pressed, ON);
    p.w(Pressed, false);
    control.request_lock();
    p.publish();
    p.heard();
    let id = p.remote.as_ref().unwrap().window.id();
    there(move |side| side.raw_window_gone(id));
    let heard = p.heard();
    let at = |what: &str| {
        heard
            .iter()
            .position(|e| e.starts_with(what))
            .unwrap_or_else(|| panic!("no {what} in {heard:?}"))
    };
    assert!(at("up Left") < at("LockLost"));
    assert!(at("keyup KeyW") < at("KeyboardLost"));
    assert_eq!(host.unlocks(), 1);
    crate::window::set_pointer_lock_host(None);
}

/// A blocking dialog stops the interface before it can publish anything: the
/// event thread refuses the presses from the moment it is asked for.
#[test]
fn a_blocking_dialog_holds_the_raw_presses() {
    let (_host, mut p) = two_threads();
    let _c = p.listen(RawInputOptions::default());
    p.turn();
    p.send(Page::mouse(ON));
    p.heard();
    let dialog = crate::shell::event_host::dialogs::BlockingDialog::open();
    assert!(dialog.is_some(), "this is an interface thread");
    p.send(Page::left(Pressed, ON));
    p.send(Page::left(Released, ON));
    let heard = p.heard();
    assert!(!heard.iter().any(|e| e.starts_with("down")), "{heard:?}");
    drop(dialog);
    p.send(Page::left(Pressed, ON));
    let heard = p.heard();
    assert!(heard.iter().any(|e| e.starts_with("down")), "{heard:?}");
}

/// One shown beside the event loop is told of when it is shown, not at the
/// end of the interface's turn.
#[cfg(feature = "file-dialogs")]
#[test]
fn a_file_dialog_holds_the_raw_presses_at_once() {
    use crate::dialogs::{pending::Ticket, request::FileDialogKind, request::Request};
    let (_host, mut p) = two_threads();
    let _c = p.listen(RawInputOptions::default());
    p.turn();
    p.send(Page::mouse(ON));
    p.heard();
    let (close, closed) = std::sync::mpsc::channel::<()>();
    let closed = Arc::new(Mutex::new(Some(closed)));
    // The event thread begins it, so the fake is that thread's, which ends
    // with the test.
    there(move |_| {
        let guard = crate::dialogs::pending::backend::set(move |_| {
            let closed = closed.lock().unwrap().take().expect("one dialog");
            Box::pin(async move {
                let _ = closed.recv();
                None
            })
        });
        std::mem::forget(guard);
    });
    let (ticket, _pending) = Ticket::new(Request::new(FileDialogKind::PickFile));
    let doc = p.rt.main.app.doc_key();
    p.rt.show_file_dialog(EventFor::Sender(Some(doc)), &ticket);
    assert!(ticket.request().is_none(), "shown");
    p.send(Page::left(Pressed, ON));
    let heard = p.heard();
    assert!(!heard.iter().any(|e| e.starts_with("down")), "{heard:?}");
    drop(close);
}
