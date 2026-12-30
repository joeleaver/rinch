//! The interface thread's event loop, over an event loop on another thread.

use std::borrow::Cow;
use std::ops::ControlFlow as Walk;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use winit::cursor::{CustomCursor, CustomCursorSource};
use winit::data_transfer::{DataTransfer, DataTransferId, TransferType, TypeHint};
use winit::dpi::PhysicalPosition;
use winit::error::{CreateWindowError, CustomCursorError, TransferError};
use winit::event::WindowEvent;
use winit::event_loop::{
    ActiveEventLoop, AsyncRequestSerial, ControlFlow, DeviceEvents, DndAction, EventLoopProxy,
    EventLoopProxyProvider, OwnedDisplayHandle,
};
use winit::monitor::{Fullscreen, MonitorHandle, MonitorHandleProvider, VideoMode};
use winit::raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, RawWindowHandle};
use winit::window::{Theme, Window, WindowAttributes, WindowId};

use super::facts::HostMonitor;
use super::test_host::TestHost;
use super::test_window::{Calls, TestWindow, take};
use super::{HostLoop, HostWindow, LoopFacts, ask_event_thread, platform};
use crate::shell::os_file_drag::ACCEPTED_ACTIONS;
use crate::shell::overlay_window::Backend;

/// What the [`FakeLoop`] was asked.
#[derive(Clone, Debug, Default)]
struct Asked {
    windows: Arc<Mutex<Vec<WindowAttributes>>>,
    calls: Calls,
    fetched: Arc<Mutex<Vec<TypeHint>>>,
    serials: Arc<Mutex<Vec<AsyncRequestSerial>>>,
    actions: Arc<Mutex<Vec<DndAction>>>,
    /// winit has forgotten the drags.
    over: Arc<AtomicBool>,
    devices: Arc<Mutex<Vec<DeviceEvents>>>,
}

impl Asked {
    fn forgotten(&self, id: DataTransferId) -> bool {
        let known = [DRAG, SECOND, TEXT].contains(&id) || (100..150).contains(&id.into_raw());
        !known || self.over.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
struct FakeLoop {
    asked: Asked,
    display: OwnedDisplayHandle,
}

impl FakeLoop {
    fn new(asked: Asked) -> Self {
        Self {
            asked,
            display: OwnedDisplayHandle::new(Arc::new(NoDisplay)),
        }
    }
}

struct NoDisplay;

impl HasDisplayHandle for NoDisplay {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Err(HandleError::Unavailable)
    }
}

#[derive(Debug)]
struct NoWake;

impl EventLoopProxyProvider for NoWake {
    fn wake_up(&self) {}
}

/// A monitor of the fake OS: not one the interface thread makes.
#[derive(Debug)]
struct OsMonitor(u128);

impl MonitorHandleProvider for OsMonitor {
    fn id(&self) -> u128 {
        self.0
    }
    fn native_id(&self) -> u64 {
        self.0 as u64 + 100
    }
    fn name(&self) -> Option<Cow<'_, str>> {
        Some(format!("monitor {}", self.0).into())
    }
    fn position(&self) -> Option<PhysicalPosition<i32>> {
        Some(PhysicalPosition::new(self.0 as i32 * 1000, 0))
    }
    fn scale_factor(&self) -> f64 {
        1.5
    }
    fn current_video_mode(&self) -> Option<VideoMode> {
        self.video_modes().next()
    }
    fn video_modes(&self) -> Box<dyn Iterator<Item = VideoMode>> {
        let mode = |w, h| VideoMode::new((w, h).into(), None, None);
        Box::new([mode(1920, 1080), mode(800, 600)].into_iter())
    }
}

fn os_monitor(id: u128) -> MonitorHandle {
    MonitorHandle(Arc::new(OsMonitor(id)))
}

/// What a drag offers: files, or text only.
#[derive(Debug)]
struct Dragged(TypeHint);

/// A type with no cross-platform name.
#[derive(Debug)]
struct Private;

impl TransferType for Private {
    fn hint(&self) -> Option<TypeHint> {
        None
    }
    fn matches(&self, _: &dyn TransferType) -> bool {
        false
    }
}

impl DataTransfer for Dragged {
    fn for_each_available_type<'this>(
        &'this self,
        func: &'_ mut dyn FnMut(&'this dyn TransferType) -> Walk<()>,
    ) {
        let _ = func(&Private).is_continue().then(|| func(&self.0));
    }
}

impl ActiveEventLoop for FakeLoop {
    fn create_proxy(&self) -> EventLoopProxy {
        EventLoopProxy::new(Arc::new(NoWake))
    }
    fn create_window(&self, attrs: WindowAttributes) -> Result<Box<dyn Window>, CreateWindowError> {
        if attrs.title == "refused" {
            return Err(CreateWindowError::PopupNotSupported);
        }
        self.asked.windows.lock().unwrap().push(attrs);
        Ok(Box::new(TestWindow {
            calls: self.asked.calls.clone(),
            given: Default::default(),
            grabs: None,
            kind: Default::default(),
            wayland: false,
            granted: Default::default(),
        }))
    }
    fn create_custom_cursor(
        &self,
        _: CustomCursorSource,
    ) -> Result<CustomCursor, CustomCursorError> {
        unimplemented!("rinch makes no custom cursor in these tests")
    }
    fn available_monitors(&self) -> Box<dyn Iterator<Item = MonitorHandle>> {
        Box::new([os_monitor(1), os_monitor(2)].into_iter())
    }
    fn primary_monitor(&self) -> Option<MonitorHandle> {
        Some(os_monitor(2))
    }
    fn listen_device_events(&self, allowed: DeviceEvents) {
        self.asked.devices.lock().unwrap().push(allowed);
    }
    fn system_theme(&self) -> Option<Theme> {
        Some(Theme::Dark)
    }
    fn set_control_flow(&self, _: ControlFlow) {
        panic!("the interface's control flow is not the event loop's");
    }
    fn control_flow(&self) -> ControlFlow {
        ControlFlow::Wait
    }
    fn exit(&self) {
        panic!("the interface ends its own loop first");
    }
    fn exiting(&self) -> bool {
        false
    }
    fn owned_display_handle(&self) -> OwnedDisplayHandle {
        self.display.clone()
    }
    fn rwh_06_handle(&self) -> &dyn HasDisplayHandle {
        &self.display
    }
    fn fetch_data_transfer(
        &self,
        id: DataTransferId,
        type_: &dyn TransferType,
    ) -> Result<AsyncRequestSerial, TransferError> {
        if self.asked.forgotten(id) {
            return Err(TransferError::UnknownTransfer(id));
        }
        self.asked
            .fetched
            .lock()
            .unwrap()
            .push(type_.hint().unwrap());
        let serial = AsyncRequestSerial::get();
        self.asked.serials.lock().unwrap().push(serial);
        Ok(serial)
    }
    fn data_transfer(&self, id: DataTransferId) -> Result<Box<dyn DataTransfer>, TransferError> {
        if self.asked.forgotten(id) {
            return Err(TransferError::UnknownTransfer(id));
        }
        let text = TypeHint::Plaintext;
        Ok(Box::new(Dragged(if id == TEXT {
            text
        } else {
            TypeHint::UriList
        })))
    }
    fn set_valid_dnd_actions(
        &self,
        _: DataTransferId,
        actions: &[DndAction],
    ) -> Result<(), TransferError> {
        self.asked.actions.lock().unwrap().extend(actions);
        Ok(())
    }
}

const DRAG: DataTransferId = DataTransferId::from_raw(4);
/// Another file drag, and one of text.
const SECOND: DataTransferId = DataTransferId::from_raw(40);
const TEXT: DataTransferId = DataTransferId::from_raw(41);

/// An event thread with a [`FakeLoop`], and the interface's stand-in for it.
fn start() -> (TestHost, HostLoop, Asked) {
    let asked = Asked::default();
    let theirs = asked.clone();
    let host = TestHost::with_loop(move || FakeLoop::new(theirs));
    let facts = read_facts();
    let event_loop = HostLoop::new(host.queue, facts);
    (host, event_loop, asked)
}

/// [`start`] for the shell's own tests: a desktop with `backend`, whose
/// compositor offers `interfaces`.
pub(crate) struct FakeDesktop {
    pub(crate) event_loop: HostLoop,
    asked: Asked,
    _host: TestHost,
}

impl FakeDesktop {
    pub(crate) fn start(backend: Backend, interfaces: &[&str]) -> Self {
        let (_host, event_loop, asked) = start();
        let mut facts = read_facts();
        facts.backend = backend;
        facts.wayland_interfaces = interfaces.iter().map(|i| i.to_string()).collect();
        // No system theme: a `RinchRuntime` started on this desktop would set
        // the process's colour scheme from one, which every other test in the
        // binary reads, restyling their windows mid-run (#3991).
        facts.system_theme = None;
        event_loop.update(facts);
        Self {
            event_loop,
            asked,
            _host,
        }
    }

    /// The titles of the OS windows made so far.
    pub(crate) fn made(&self) -> Vec<String> {
        let windows = self.asked.windows.lock().unwrap();
        windows.iter().map(|a| a.title.clone()).collect()
    }
}

fn read_facts() -> LoopFacts {
    ask_event_thread(|side| LoopFacts::read(side.event_loop.expect("a loop"))).unwrap()
}

fn titled(title: &str) -> WindowAttributes {
    WindowAttributes::default().with_title(title)
}

/// A window the interface makes lives on the event thread; its stand-in is
/// what the interface gets, at once, with its facts.
#[test]
fn a_window_is_made_on_the_event_thread() {
    let (_host, event_loop, asked) = start();
    let window = event_loop.create_window(titled("one")).expect("a window");
    assert!(window.cast_ref::<HostWindow>().is_some());
    assert_eq!(window.surface_size(), (640, 480).into());
    let made: Vec<String> = asked
        .windows
        .lock()
        .unwrap()
        .iter()
        .map(|a| a.title.clone())
        .collect();
    assert_eq!(made, ["one"]);
    let id = window.id();
    let there = ask_event_thread(move |side| side.host.window(id).is_some());
    assert_eq!(there, Ok(true));
}

/// winit's own refusal comes back to the caller.
#[test]
fn a_refused_window_says_why() {
    let (_host, event_loop, _) = start();
    let refused = event_loop.create_window(titled("refused"));
    assert!(matches!(refused, Err(CreateWindowError::PopupNotSupported)));
}

/// A popup's parent is found on the event thread, where its handle is read;
/// the interface's stand-in has none to give.
#[test]
fn a_child_window_gets_its_parents_real_handle() {
    let (_host, event_loop, asked) = start();
    let parent = event_loop.create_window(titled("parent")).unwrap();
    let child = platform::create_child_window(&event_loop, &*parent, titled("child")).unwrap();
    let handle = asked.windows.lock().unwrap()[1].parent_window().copied();
    assert!(matches!(handle, Some(RawWindowHandle::Win32(h)) if h.hwnd.get() == 77));
    assert_ne!(child.id(), parent.id());
    // The parent closed first: there is nothing to put a child on.
    struct Gone(winit::window::WindowId);
    let gone = Gone(parent.id());
    drop(parent);
    assert!(event_loop.create(Some(gone.0), titled("orphan")).is_err());
    assert_eq!(asked.windows.lock().unwrap().len(), 2);
}

/// The monitors are copies any thread may read, the ones a window answers
/// among them, and they change for every window with the loop's facts.
#[test]
fn the_monitors_are_the_event_loops() {
    let (_host, event_loop, _) = start();
    let window = event_loop.create_window(titled("one")).unwrap();
    for all in [event_loop.available_monitors(), window.available_monitors()] {
        let all: Vec<_> = all.collect();
        assert!(all.iter().all(|m| m.cast_ref::<HostMonitor>().is_some()));
        let real = [os_monitor(1), os_monitor(2)];
        for (copy, real) in all.iter().zip(&real) {
            assert_eq!(copy.id(), real.id());
            assert_eq!(copy.native_id(), real.native_id());
            assert_eq!(copy.name(), real.name());
            assert_eq!(copy.position(), real.position());
            assert_eq!(copy.scale_factor(), real.scale_factor());
            assert_eq!(copy.current_video_mode(), real.current_video_mode());
            assert!(copy.video_modes().eq(real.video_modes()));
        }
        assert_eq!(all.len(), real.len());
    }
    assert_eq!(event_loop.primary_monitor().map(|m| m.id()), Some(2));
    assert_eq!(window.primary_monitor().map(|m| m.id()), Some(2));
    assert_eq!(event_loop.system_theme(), Some(Theme::Dark));

    let mut facts = read_facts();
    facts.monitors.all.truncate(1);
    facts.monitors.primary = None;
    facts.system_theme = None;
    event_loop.update(facts);
    assert_eq!(window.available_monitors().count(), 1);
    assert_eq!(event_loop.available_monitors().count(), 1);
    assert!(window.primary_monitor().is_none());
    assert_eq!(event_loop.system_theme(), None);
}

/// A monitor the interface names in a request is a copy, which no backend can
/// use: the event thread puts the OS's own in its place.
#[test]
fn a_fullscreen_window_gets_the_real_monitor() {
    let (_host, event_loop, asked) = start();
    let second = event_loop.available_monitors().nth(1);
    let mode = second.as_ref().unwrap().video_modes().next().unwrap();
    let on = |f| titled("full").with_fullscreen(Some(f));
    let _borderless = event_loop.create_window(on(Fullscreen::Borderless(second.clone())));
    let _exclusive =
        event_loop.create_window(on(Fullscreen::Exclusive(second.clone().unwrap(), mode)));
    // One that was unplugged meanwhile: the OS picks for a borderless window,
    // and an exclusive one, which needs it, is made windowed.
    let mut facts = read_facts();
    facts.monitors.all = vec![super::facts::snapshot(&os_monitor(9))];
    event_loop.update(facts);
    let lost = event_loop.available_monitors().next().unwrap();
    let _lost = event_loop.create_window(on(Fullscreen::Borderless(Some(lost.clone()))));
    let _lost = event_loop.create_window(on(Fullscreen::Exclusive(lost, mode)));

    let windows = asked.windows.lock().unwrap();
    let is_real = |m: &MonitorHandle| m.cast_ref::<OsMonitor>().is_some_and(|m| m.0 == 2);
    assert!(matches!(&windows[0].fullscreen, Some(Fullscreen::Borderless(Some(m))) if is_real(m)));
    assert!(matches!(&windows[1].fullscreen, Some(Fullscreen::Exclusive(m, _)) if is_real(m)));
    assert_eq!(windows[2].fullscreen, Some(Fullscreen::Borderless(None)));
    assert_eq!(windows[3].fullscreen, None);
}

/// When the interface's loop sleeps and ends is its own affair: neither
/// reaches the event loop (which panics here if asked).
#[test]
fn the_control_flow_and_the_end_are_the_interfaces_own() {
    let (_host, event_loop, _) = start();
    event_loop.set_control_flow(ControlFlow::Poll);
    assert_eq!(event_loop.control_flow(), ControlFlow::Poll);
    assert!(!event_loop.exiting());
    event_loop.exit();
    assert!(event_loop.exiting());
    ask_event_thread(|_| ()).expect("and the event loop runs on");
}

/// A file drag's questions are answered by the event loop, each type by its
/// cross-platform name; one that has none does not cross.
#[test]
fn a_file_drag_is_asked_of_the_event_loop() {
    let (_host, event_loop, asked) = start();
    let transfer = event_loop.data_transfer(DRAG).expect("the drag");
    assert!(transfer.has_type(&TypeHint::UriList));
    assert_eq!(transfer.available_types().len(), 1);
    assert!(
        event_loop
            .fetch_data_transfer(DRAG, &TypeHint::UriList)
            .is_ok()
    );
    assert!(event_loop.fetch_data_transfer(DRAG, &Private).is_err());
    assert_eq!(*asked.fetched.lock().unwrap(), [TypeHint::UriList]);
    let other = DataTransferId::from_raw(5);
    assert!(matches!(
        event_loop.fetch_data_transfer(other, &TypeHint::UriList),
        Err(TransferError::UnknownTransfer(id)) if id == other
    ));
    assert!(event_loop.data_transfer(other).is_err());
    event_loop.listen_device_events(DeviceEvents::Never);
    ask_event_thread(|_| ()).unwrap();
    assert_eq!(*asked.devices.lock().unwrap(), [DeviceEvents::Never]);
}

/// `event` comes for window `window`.
fn os_event(window: usize, event: WindowEvent) {
    let window = WindowId::from_raw(window);
    ask_event_thread(move |side| {
        let event_loop = side.event_loop.expect("a loop");
        side.host.file_drag_event(event_loop, window, &event);
    })
    .unwrap();
}

fn entered(id: DataTransferId, position: Option<PhysicalPosition<f64>>) -> WindowEvent {
    WindowEvent::DragEntered { id, position }
}

fn moved(id: DataTransferId) -> WindowEvent {
    WindowEvent::DragPosition {
        id,
        position: (1.0, 2.0).into(),
        proposed_action: None,
    }
}

fn dropped(id: DataTransferId) -> WindowEvent {
    WindowEvent::DragDropped {
        id,
        proposed_action: None,
    }
}

/// A file drag's source is answered as its events come, and the interface that
/// gets to them after the drag is over still finds the drag and its files.
#[test]
fn a_file_drag_does_not_wait_for_the_interface() {
    let here = Some((1.0, 2.0).into());
    for (events, asked_after) in [
        (
            vec![entered(DRAG, None), moved(DRAG), moved(DRAG), dropped(DRAG)],
            1,
        ),
        (vec![entered(DRAG, here), moved(DRAG), dropped(DRAG)], 0),
        (vec![entered(DRAG, None), dropped(DRAG)], 1),
    ] {
        let (_host, event_loop, asked) = start();
        for (at, event) in events.into_iter().enumerate() {
            os_event(1, event);
            let actions = asked.actions.lock().unwrap().clone();
            assert_eq!(actions, ACCEPTED_ACTIONS, "accepted on entry, once");
            let fetched = asked.fetched.lock().unwrap().clone();
            let wanted = if at < asked_after { 0 } else { 1 };
            assert_eq!(fetched, vec![TypeHint::UriList; wanted], "event {at}");
        }
        let made = asked.serials.lock().unwrap().clone();
        asked.over.store(true, Ordering::Relaxed);

        let transfer = event_loop.data_transfer(DRAG).expect("the drag");
        assert!(transfer.has_type(&TypeHint::UriList));
        let accept = event_loop.set_valid_dnd_actions(DRAG, &ACCEPTED_ACTIONS);
        assert!(accept.is_ok());
        let request = event_loop.fetch_data_transfer(DRAG, &TypeHint::UriList);
        assert_eq!([request.expect("its files")], *made);
        assert_eq!(*asked.actions.lock().unwrap(), ACCEPTED_ACTIONS, "once");
        assert!(event_loop.data_transfer(DRAG).is_err(), "done with");
    }
}

/// A request that failed is made again at the drop, and only then.
#[test]
fn a_file_drags_failed_request_is_made_again_at_the_drop() {
    let (_host, event_loop, asked) = start();
    os_event(1, entered(DRAG, None));
    asked.over.store(true, Ordering::Relaxed);
    os_event(1, moved(DRAG));
    asked.over.store(false, Ordering::Relaxed);
    os_event(1, moved(DRAG));
    assert_eq!(*asked.fetched.lock().unwrap(), []);
    os_event(1, dropped(DRAG));
    let made = asked.serials.lock().unwrap().clone();
    let request = event_loop.fetch_data_transfer(DRAG, &TypeHint::UriList);
    assert_eq!([request.expect("its files")], *made);
}

/// Each drag keeps its own files however many come before the interface asks,
/// and one that offers none is not accepted.
#[test]
fn a_file_drag_keeps_its_own_files() {
    let (_host, event_loop, asked) = start();
    os_event(1, entered(TEXT, None));
    os_event(1, moved(TEXT));
    assert_eq!(*asked.actions.lock().unwrap(), []);
    assert_eq!(*asked.fetched.lock().unwrap(), []);
    // The interface is stuck for all of these.
    let drags: Vec<_> = (0..50).map(|n| DataTransferId::from_raw(100 + n)).collect();
    for id in &drags {
        os_event(1, entered(*id, None));
        os_event(1, dropped(*id));
    }
    let made = asked.serials.lock().unwrap().clone();
    asked.over.store(true, Ordering::Relaxed);
    let files = |id: &DataTransferId| event_loop.fetch_data_transfer(*id, &TypeHint::UriList);
    let taken: Vec<_> = drags.iter().rev().map(|id| files(id).unwrap()).collect();
    assert_eq!(taken, made.into_iter().rev().collect::<Vec<_>>());
}

/// macOS keeps a drag's id when it comes back to a window or goes on to
/// another: each entry has its own files, asked for as its events came, and
/// the interface that gets to them later finds each one's.
#[test]
fn a_file_drag_that_enters_again_with_its_id_is_a_new_one() {
    for (windows, first_has_files) in [([1, 1], true), ([1, 2], true), ([1, 2], false)] {
        let (_host, event_loop, asked) = start();
        os_event(windows[0], entered(DRAG, None));
        if first_has_files {
            os_event(windows[0], moved(DRAG));
        }
        os_event(windows[1], entered(DRAG, None));
        os_event(windows[1], moved(DRAG));
        os_event(windows[1], dropped(DRAG));
        let made = asked.serials.lock().unwrap().clone();
        assert_eq!(made.len(), 1 + usize::from(first_has_files));
        asked.over.store(true, Ordering::Relaxed);

        let files = || event_loop.fetch_data_transfer(DRAG, &TypeHint::UriList);
        event_loop.drag_entered(DRAG);
        assert!(event_loop.data_transfer(DRAG).is_ok());
        if first_has_files {
            assert_eq!(files().expect("the first entry's"), made[0]);
            assert!(files().is_err(), "not the second's");
        }
        event_loop.drag_entered(DRAG);
        assert!(event_loop.data_transfer(DRAG).is_ok());
        assert_eq!(files().expect("the second's"), *made.last().unwrap());
        assert!(event_loop.data_transfer(DRAG).is_err(), "done with");
    }
}

/// A drag nobody will ask about is not kept: one that never had a position
/// when the next comes to its window, and any when its window goes.
#[test]
fn a_file_drag_nobody_asks_about_is_not_kept() {
    let (_host, event_loop, asked) = start();
    os_event(1, entered(DRAG, None));
    os_event(2, entered(SECOND, None));
    asked.over.store(true, Ordering::Relaxed);
    assert!(event_loop.data_transfer(DRAG).is_ok(), "another window's");
    os_event(1, entered(TEXT, None));
    assert!(event_loop.data_transfer(DRAG).is_err(), "replaced");
    asked.over.store(false, Ordering::Relaxed);
    os_event(2, dropped(SECOND));
    asked.over.store(true, Ordering::Relaxed);
    ask_event_thread(|side| side.host.remove_window(WindowId::from_raw(2))).unwrap();
    assert!(event_loop.data_transfer(SECOND).is_err(), "its window went");
}

/// Once the event loop is over nothing waits for it: a window cannot be made
/// and a drag is unknown.
#[test]
fn a_loop_that_ended_makes_no_window() {
    let (mut host, event_loop, asked) = start();
    host.end();
    assert!(event_loop.create_window(titled("late")).is_err());
    assert!(event_loop.data_transfer(DRAG).is_err());
    assert!(asked.windows.lock().unwrap().is_empty());
    assert_eq!(take(&asked.calls), [""; 0]);
}

macro_rules! loop_methods {
    ($list:ident: $($method:ident)+) => {
        const $list: &[&str] = &[$(stringify!($method)),+];
        /// Does not compile for a name that is not `ActiveEventLoop`'s.
        const _: fn() = || {
            $(let _ = <HostLoop as ActiveEventLoop>::$method;)+
        };
    };
}

// Every method of `ActiveEventLoop`. One that winit adds with a default body
// must be put in one of the two by hand when the pinned winit changes.
loop_methods! { ANSWERED: create_proxy create_window create_custom_cursor available_monitors
primary_monitor listen_device_events system_theme set_control_flow control_flow exit exiting
owned_display_handle rwh_06_handle fetch_data_transfer data_transfer set_valid_dnd_actions }
loop_methods! { UNSUPPORTED: start_drag clipboard set_clipboard primary_selection_ext }

/// The stand-in defines the first list; the crate's own code calls nothing of
/// the second, whose defaults would refuse what the real loop can do.
#[test]
fn the_loops_methods_are_answered_or_never_used() {
    let source = include_str!("event_loop.rs");
    let body = &source[source.find("impl ActiveEventLoop for HostLoop {").unwrap()..];
    let body = &body[..body.find("\n}\n").unwrap()];
    let mut defined: Vec<&str> = body
        .lines()
        .filter_map(|line| line.strip_prefix("    fn ")?.split('(').next())
        .collect();
    let mut answered = ANSWERED.to_vec();
    defined.sort_unstable();
    answered.sort_unstable();
    assert_eq!(defined, answered);
    let used = super::source_tests::covered_sources()
        .into_iter()
        .find(|text| {
            UNSUPPORTED
                .iter()
                .any(|name| text.contains(&format!("event_loop.{name}(")))
        });
    assert_eq!(used, None);
}

/// For the blocking dialogs' tests.
#[cfg(feature = "file-dialogs")]
impl TestHost {
    /// One whose event loop runs, as far as commands can tell.
    pub(crate) fn with_fake_loop() -> Self {
        start().0
    }
}
