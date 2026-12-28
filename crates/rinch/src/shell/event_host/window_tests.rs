//! What a [`HostWindow`] does with every method of winit's `Window`.

use std::collections::BTreeSet;

use winit::cursor::{Cursor, CursorIcon};
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::window::*;

use super::platform::{self, WindowSystem};
use super::test_host::{TestHost, mail_of, os_window};
use super::test_window::{Calls, TestWindow, take};
use super::{
    HostWindow, WindowFacts, ask_event_thread, ask_window, on_window, resize_window, update_facts,
};

/// How a stand-in answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// From what the event thread last sent, or what never changes.
    Known,
    /// What the interface last asked for.
    LastAsked,
    /// Kept for the interface's own loop.
    Local,
    /// Nothing to answer, or an answer that says only that it was sent.
    Posted,
    /// The window's own answer, waited for.
    RoundTrip,
    /// `Unavailable`: only the event thread may use a raw handle.
    Refused,
}
use Answer::*;

macro_rules! window_methods {
    ($($answer:ident: $($method:ident)+;)+) => {
        const METHODS: &[(&str, Answer)] = &[$($((stringify!($method), $answer),)+)+];

        /// Does not compile for a name that is not a method of `Window`.
        #[allow(dead_code)]
        fn each_is_a_method_of_window() {
            $($(let _ = <HostWindow as Window>::$method;)+)+
        }
    };
}

// Every method of `Window`, but for the three deprecated IME ones, which winit
// defines through `request_ime_update` and `ime_capabilities`. A method winit
// adds is either required, and then the stand-in does not compile without it,
// or has a default body: look for those when the pinned winit changes.
window_methods! {
    Known: id window_type scale_factor surface_position outer_position surface_size outer_size
        safe_area is_visible is_minimized is_maximized fullscreen has_focus theme current_monitor
        available_monitors primary_monitor;
    LastAsked: positioner surface_resize_increments is_resizable enabled_buttons is_decorated
        ime_capabilities title;
    // Its own loop delivers the redraw.
    Local: request_redraw;
    Posted: set_positioner pre_present_notify reset_dead_keys set_outer_position
        request_surface_size set_min_surface_size set_max_surface_size
        set_surface_resize_increments set_title set_transparent set_blur set_visible
        set_resizable set_enabled_buttons set_minimized set_maximized set_fullscreen
        set_decorations set_window_level set_window_icon request_ime_update focus_window
        request_user_attention set_theme set_content_protected set_cursor set_cursor_visible
        drag_window drag_resize_window show_window_menu;
    RoundTrip: set_cursor_position set_cursor_grab set_cursor_hittest;
    Refused: rwh_06_display_handle rwh_06_window_handle;
}

fn methods(answer: Answer) -> impl Iterator<Item = &'static str> {
    METHODS
        .iter()
        .filter(move |(_, a)| *a == answer)
        .map(|(name, _)| *name)
}

/// A stand-in and the calls the window behind it gets.
fn stand_in() -> (Box<dyn Window>, Calls) {
    let window = TestWindow::default();
    let calls = window.calls.clone();
    let window = os_window(Box::new(window));
    assert!(window.cast_ref::<HostWindow>().is_some());
    take(&calls); // the questions it was made from
    (window, calls)
}

/// Wait until everything posted so far has run.
fn settle() {
    ask_event_thread(|_| ()).expect("the event thread runs");
}

/// A positioner that is not the default one.
fn below() -> WindowPositioner {
    let mut positioner = WindowPositioner::default();
    positioner.offset = PhysicalPosition::new(0, 7).into();
    positioner
}

/// Call the method `name` of `w`; for one with a result that can say no,
/// whether it did.
fn call(w: &dyn Window, name: &str) -> Option<bool> {
    let at = PhysicalPosition::new(1, 2).into();
    let size = PhysicalSize::new(10, 20).into();
    match name {
        "set_positioner" => w.set_positioner(below()),
        "request_redraw" => w.request_redraw(),
        "pre_present_notify" => w.pre_present_notify(),
        "reset_dead_keys" => w.reset_dead_keys(),
        "set_outer_position" => w.set_outer_position(at),
        "request_surface_size" => drop(w.request_surface_size(size)),
        "set_min_surface_size" => w.set_min_surface_size(Some(size)),
        "set_max_surface_size" => w.set_max_surface_size(Some(size)),
        "set_surface_resize_increments" => w.set_surface_resize_increments(Some(size)),
        "set_title" => w.set_title("t"),
        "set_transparent" => w.set_transparent(true),
        "set_blur" => w.set_blur(true),
        "set_visible" => w.set_visible(false),
        "set_resizable" => w.set_resizable(false),
        "set_enabled_buttons" => w.set_enabled_buttons(WindowButtons::empty()),
        "set_minimized" => w.set_minimized(true),
        "set_maximized" => w.set_maximized(false),
        "set_fullscreen" => w.set_fullscreen(None),
        "set_decorations" => w.set_decorations(false),
        "set_window_level" => w.set_window_level(WindowLevel::AlwaysOnTop),
        "set_window_icon" => w.set_window_icon(None),
        "request_ime_update" => w.request_ime_update(ImeRequest::Disable).unwrap(),
        "focus_window" => w.focus_window(),
        "request_user_attention" => w.request_user_attention(Some(UserAttentionType::Critical)),
        "set_theme" => w.set_theme(Some(Theme::Dark)),
        "set_content_protected" => w.set_content_protected(true),
        "set_cursor" => w.set_cursor(Cursor::Icon(CursorIcon::Text)),
        "set_cursor_visible" => w.set_cursor_visible(false),
        "show_window_menu" => w.show_window_menu(at),
        "drag_window" => return Some(w.drag_window().is_ok()),
        "drag_resize_window" => {
            return Some(w.drag_resize_window(ResizeDirection::East).is_ok());
        }
        "set_cursor_position" => return Some(w.set_cursor_position(at).is_ok()),
        "set_cursor_grab" => return Some(w.set_cursor_grab(CursorGrabMode::Locked).is_ok()),
        "set_cursor_hittest" => return Some(w.set_cursor_hittest(false).is_ok()),
        "id" => drop(w.id()),
        "window_type" => drop(w.window_type()),
        "scale_factor" => drop(w.scale_factor()),
        "surface_position" => drop(w.surface_position()),
        "outer_position" => drop(w.outer_position()),
        "surface_size" => drop(w.surface_size()),
        "outer_size" => drop(w.outer_size()),
        "safe_area" => drop(w.safe_area()),
        "is_visible" => drop(w.is_visible()),
        "is_minimized" => drop(w.is_minimized()),
        "is_maximized" => drop(w.is_maximized()),
        "fullscreen" => drop(w.fullscreen()),
        "has_focus" => drop(w.has_focus()),
        "theme" => drop(w.theme()),
        "current_monitor" => drop(w.current_monitor()),
        "available_monitors" => drop(w.available_monitors()),
        "primary_monitor" => drop(w.primary_monitor()),
        "positioner" => drop(w.positioner()),
        "surface_resize_increments" => drop(w.surface_resize_increments()),
        "is_resizable" => drop(w.is_resizable()),
        "enabled_buttons" => drop(w.enabled_buttons()),
        "is_decorated" => drop(w.is_decorated()),
        "ime_capabilities" => drop(w.ime_capabilities()),
        "title" => drop(w.title()),
        "rwh_06_display_handle" => assert!(w.rwh_06_display_handle().display_handle().is_err()),
        "rwh_06_window_handle" => assert!(w.rwh_06_window_handle().window_handle().is_err()),
        other => panic!("`{other}` is listed and never called"),
    }
    None
}

/// The list is what `window.rs` defines, no more and no less: a method left to
/// winit's default body (`positioner` has one that forgets) is caught.
#[test]
fn the_list_is_what_the_stand_in_defines() {
    let source = include_str!("window.rs");
    let start = source
        .find("impl Window for HostWindow {")
        .expect("the impl");
    let body = &source[start..];
    let body = &body[..body.find("\n}\n").expect("its end")];
    let defined: Vec<&str> = body
        .lines()
        .filter_map(|line| line.strip_prefix("    fn ")?.split('(').next())
        .collect();
    let listed: BTreeSet<&str> = METHODS.iter().map(|(name, _)| *name).collect();
    assert_eq!(listed.len(), METHODS.len(), "a method is listed twice");
    assert_eq!(BTreeSet::from_iter(defined), listed);
}

/// Answering from here never touches the window's thread, so none of these
/// waits.
#[test]
fn what_the_stand_in_knows_it_does_not_ask() {
    let _host = TestHost::start();
    let (window, calls) = stand_in();
    for answer in [Known, LastAsked, Local, Refused] {
        for name in methods(answer) {
            call(&*window, name);
            settle();
            assert_eq!(take(&calls), [""; 0], "{name} asked the window");
        }
    }
}

/// Every other method reaches the same method of the window, once, on the
/// event thread, with the arguments a call without the stand-in brings. A posted one says it was sent; a round trip brings back the
/// window's refusal.
#[test]
fn every_change_reaches_the_window_on_its_own_thread() {
    let _host = TestHost::start();
    let direct = TestWindow::default();
    let window = TestWindow::default();
    let (calls, given) = (window.calls.clone(), window.given.clone());
    let window = os_window(Box::new(window));
    take(&calls);
    let event_thread = ask_event_thread(|_| std::thread::current().id()).unwrap();
    assert_ne!(event_thread, std::thread::current().id());
    for (answer, ok) in [(Posted, true), (RoundTrip, false)] {
        for name in methods(answer) {
            let answered = call(&*window, name);
            assert!(answered.is_none_or(|a| a == ok), "{name}: {answered:?}");
            settle();
            assert_eq!(*calls.lock().unwrap(), [(name, event_thread)]);
            take(&calls);
            call(&direct, name);
            assert_eq!(
                std::mem::take(&mut *given.lock().unwrap()),
                std::mem::take(&mut *direct.given.lock().unwrap()),
                "{name}'s arguments"
            );
        }
    }
}

/// Before anything is asked of it, a stand-in answers what the window does.
#[test]
fn a_new_stand_in_answers_as_the_window_does() {
    let _host = TestHost::start();
    let real = TestWindow::default();
    let (window, _) = stand_in();
    let answers = |w: &dyn Window| {
        (
            (
                w.window_type(),
                w.scale_factor(),
                w.surface_position(),
                w.outer_position().unwrap(),
                w.surface_size(),
                w.outer_size(),
                w.safe_area(),
            ),
            (
                w.is_visible(),
                w.is_minimized(),
                w.is_maximized(),
                w.fullscreen(),
                w.has_focus(),
                w.theme(),
            ),
            (
                w.positioner(),
                w.surface_resize_increments(),
                w.is_resizable(),
                w.enabled_buttons(),
                w.is_decorated(),
                w.ime_capabilities(),
                w.title(),
            ),
        )
    };
    assert_eq!(answers(&*window), answers(&real));
    assert_eq!(platform::win32_hwnd(&*window), Some(77), "read once");
    assert_eq!(platform::window_system_of(&*window), WindowSystem::Win32);
}

/// What the interface sets, it knows at once.
#[test]
fn a_setting_is_answered_as_it_was_last_asked() {
    let _host = TestHost::start();
    let (window, _) = stand_in();
    window.set_title("new");
    window.set_positioner(below());
    window.set_resizable(false);
    window.set_decorations(false);
    window.set_enabled_buttons(WindowButtons::MAXIMIZE);
    // Logical px, answered in physical ones at the window's 2x.
    window.set_surface_resize_increments(Some(LogicalSize::new(8, 16).into()));
    assert_eq!(window.title(), "new");
    assert_eq!(window.positioner(), below());
    platform::reposition_popup(&*window, WindowPositioner::default());
    #[cfg(freedesktop)]
    assert_eq!(window.positioner(), WindowPositioner::default());
    assert!(!window.is_resizable());
    assert!(!window.is_decorated());
    assert_eq!(window.enabled_buttons(), WindowButtons::MAXIMIZE);
    assert_eq!(
        window.surface_resize_increments(),
        Some(PhysicalSize::new(16, 32))
    );
}

/// What the OS decides is not answered from the request: a window asked to
/// become smaller has its old size until the event says otherwise, and then
/// all its facts are the event's.
#[test]
fn the_os_state_changes_with_the_event_that_brings_it() {
    let _host = TestHost::start();
    let (window, _) = stand_in();
    window.set_maximized(false);
    window.set_visible(false);
    settle();
    assert!(window.is_maximized());
    assert_eq!(window.is_visible(), Some(true));
    let mut facts = ask_window(&*window, WindowFacts::read).unwrap();
    facts.surface_size = PhysicalSize::new(320, 200);
    facts.maximized = false;
    facts.frame_position = Some(PhysicalPosition::new(-9, 9));
    facts.outer_position = None;
    window.cast_ref::<HostWindow>().unwrap().update(facts);
    assert_eq!(window.surface_size(), PhysicalSize::new(320, 200));
    assert!(!window.is_maximized());
    assert!(window.outer_position().is_err());
    assert_eq!(
        platform::outer_position(&*window),
        Some(PhysicalPosition::new(-9, 9)),
        "the frame as rinch reads it, not winit's"
    );
}

/// The IME's answers, which the caller acts on, are the ones winit's own
/// windows give for the requests made so far.
#[test]
fn an_ime_request_is_judged_by_the_ones_before_it() {
    let _host = TestHost::start();
    let (window, calls) = stand_in();
    let enable = || {
        ImeRequest::Enable(
            ImeEnableRequest::new(ImeCapabilities::new(), ImeRequestData::default()).unwrap(),
        )
    };
    let update = || ImeRequest::Update(ImeRequestData::default());
    assert_eq!(
        window.request_ime_update(update()),
        Err(ImeRequestError::NotEnabled)
    );
    assert_eq!(window.request_ime_update(enable()), Ok(()));
    assert!(window.ime_capabilities().is_some());
    assert_eq!(
        window.request_ime_update(enable()),
        Err(ImeRequestError::AlreadyEnabled)
    );
    assert_eq!(window.request_ime_update(update()), Ok(()));
    assert_eq!(window.request_ime_update(ImeRequest::Disable), Ok(()));
    assert_eq!(window.ime_capabilities(), None);
    settle();
    assert_eq!(
        take(&calls),
        ["request_ime_update"; 3],
        "a refused one is not sent"
    );
}

/// winit sends no `SurfaceResized` for a size it grants at once. An interface
/// that posted the request could not be told, so the event thread is: it owes
/// the event.
#[test]
fn a_size_granted_at_once_is_owed_as_an_event() {
    let _host = TestHost::start();
    let (window, _) = stand_in();
    let size = PhysicalSize::new(10, 20);
    assert_eq!(window.request_surface_size(size.into()), None);
    let owed = || ask_event_thread(|side| side.host.take_resized()).unwrap();
    assert_eq!(owed(), [(window.id(), PhysicalSize::new(700, 500))]);
    assert_eq!(owed(), [], "once");
    // A real window's answer is the caller's, as it always was.
    let real = TestWindow::default();
    let now = resize_window(&real, move |w| w.request_surface_size(size.into()));
    assert_eq!(now, Some(PhysicalSize::new(700, 500)));
}

/// A frame that needs the new size waits for it. The stand-in has it from then
/// on, against mail that was on its way, and no event says it, or one posted
/// before it, again.
#[test]
fn a_size_waited_for_is_known_at_once_and_for_good() {
    let _host = TestHost::start();
    let (window, _) = stand_in();
    let (_, mail) = mail_of(&*window);
    let asked = PhysicalSize::new(10, 20);
    let granted = PhysicalSize::new(700, 500);
    assert_eq!(window.request_surface_size(asked.into()), None);
    let now = resize_window(&*window, move |w| w.request_surface_size(asked.into()));
    assert_eq!(now, Some(granted));
    assert_eq!(window.surface_size(), granted);
    let (owed, since) = mail_of(&*window);
    assert_eq!(owed, []);
    assert!(!update_facts(&*window, mail), "older");
    assert_eq!(window.surface_size(), granted);
    assert!(update_facts(&*window, since), "read since");
    // One that waits for the compositor: its event will say.
    assert_eq!(resize_window(&*window, |_| None), None);
}

/// A region for the frame that follows is set when the call returns: the frame
/// is presented from another thread, and would overtake it. One with a commit
/// of its own is not waited for.
#[cfg(freedesktop)]
#[test]
fn a_region_for_the_next_frame_is_waited_for() {
    let _host = TestHost::start();
    for commit in [false, true] {
        let mut window = TestWindow::default();
        window.wayland = true;
        let window = os_window(Box::new(window));
        assert_eq!(platform::window_system_of(&*window), WindowSystem::Wayland);
        let (returned, has_returned) = std::sync::mpsc::channel();
        let (say, waited) = std::sync::mpsc::channel();
        // The event thread is held before it can come to the region, until the
        // call has returned, or for as long as says that it waits.
        let limit = std::time::Duration::from_millis(if commit { 30_000 } else { 300 });
        super::on_event_thread(move |_| {
            say.send(has_returned.recv_timeout(limit).is_err()).unwrap();
        });
        platform::set_input_region(&*window, None, None, commit);
        returned.send(()).ok();
        assert_eq!(waited.recv().unwrap(), !commit, "commit: {commit}");
    }
}

/// Dropping the stand-in drops the window on its own thread, after what was
/// asked of it before.
#[test]
fn the_window_goes_with_its_stand_in_on_its_own_thread() {
    let _host = TestHost::start();
    let (window, calls) = stand_in();
    let event_thread = ask_event_thread(|_| std::thread::current().id()).unwrap();
    let id = window.id();
    window.set_title("asked");
    drop(window);
    let kept = ask_event_thread(move |side| side.host.window(id).is_some()).unwrap();
    assert!(!kept);
    assert_eq!(
        *calls.lock().unwrap(),
        ["set_title", "window_type", "drop"].map(|call| (call, event_thread))
    );
}

/// After the event loop ended, a window still held answers and takes calls,
/// and says of a round trip that it failed.
#[test]
fn a_stand_in_outlives_the_event_loop() {
    let mut host = TestHost::start();
    let (window, calls) = stand_in();
    host.end();
    assert_eq!(
        take(&calls),
        ["drop"],
        "the real window went with its thread"
    );
    window.set_title("late");
    assert_eq!(window.surface_size(), PhysicalSize::new(640, 480));
    assert!(window.set_cursor_grab(CursorGrabMode::Locked).is_err());
    assert!(ask_window(&*window, |_| ()).is_err());
    on_window(&*window, |_| panic!("there is no window to run with"));
}
