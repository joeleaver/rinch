//! The seam between the desktop runtime and the operating system's event loop
//! (#3893, stage E2 of `docs/design/interface-threads.md`).
//!
//! winit, muda, the tray, the native dialogs and the OS's own window calls
//! belong to **the event thread**. The documents, signals and app code belong
//! to **the interface thread**. Today both are the process's main thread; a
//! later stage gives the interface a thread of its own. This module is the one
//! place that knows which of the two it is:
//!
//! - [`on_event_thread`] posts a closure to the event thread, and
//!   [`ask_event_thread`] waits for its answer. With one thread both run it
//!   at once, in place, so the order of calls is what it was without them.
//! - [`on_window`], [`ask_window`] and [`resize_window`] do the same for one
//!   window: a real winit window is called directly, a stand-in's closure
//!   runs on the event thread with the real window.
//! - [`HostWindow`] and [`HostLoop`] stand in for winit's `Window` and
//!   `ActiveEventLoop` where the interface has a thread of its own. They
//!   answer from [`WindowFacts`] and [`LoopFacts`], which the event thread
//!   sends, and post everything else.
//! - [`platform`] holds **every** cast of a winit object to a platform's own
//!   interface (a `…Ext…` trait or a raw handle): such a cast fails on a
//!   stand-in, so it may only be made on the event thread's side. A source
//!   test (`source_tests`) fails for one made anywhere else in the crate.
//!
//! **Who may wait:** the interface may wait for the event thread, never the
//! reverse. [`ask_event_thread`] on the event thread of a two-thread program
//! fails a debug assertion.

mod queue;

#[cfg(feature = "windowing")]
pub(crate) mod dialogs;
#[cfg(feature = "windowing")]
mod event_loop;
#[cfg(feature = "windowing")]
mod facts;
#[cfg(feature = "windowing")]
mod file_drags;
#[cfg(feature = "windowing")]
pub(crate) mod platform;
#[cfg(feature = "gpu-renderer")]
pub(crate) mod presenters;
#[cfg(feature = "windowing")]
pub(crate) mod raw;
#[cfg(feature = "windowing")]
mod window;

#[cfg(all(test, feature = "windowing"))]
pub(crate) mod loop_tests;
#[cfg(all(test, feature = "gpu-renderer"))]
mod presenters_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(all(test, feature = "windowing"))]
mod source_tests;
#[cfg(all(test, feature = "windowing"))]
pub(crate) mod test_host;
#[cfg(all(test, feature = "windowing"))]
pub(crate) mod test_window;
#[cfg(all(test, feature = "windowing"))]
mod window_tests;

use std::cell::Cell;

#[cfg(feature = "windowing")]
use crate::shell::softbuffer_renderer::PresentTarget;
#[cfg(feature = "windowing")]
use winit::{dpi::PhysicalSize, window::Window, window::WindowId};

pub(crate) use queue::Queue;
#[cfg(feature = "windowing")]
pub(crate) use {
    event_loop::HostLoop,
    facts::{LoopFacts, Redraws, WindowFacts},
    window::HostWindow,
};

/// The event loop is ending or over: nothing answers any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LoopGone;

impl std::fmt::Display for LoopGone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the event loop has ended")
    }
}

/// What a thread is to the seam.
#[cfg_attr(
    not(feature = "windowing"),
    allow(dead_code, reason = "only a program with windows has two threads")
)]
#[derive(Clone, Copy)]
pub(crate) enum Role {
    /// The interface and the event loop share this thread, or it is neither
    /// (a worker the app started): closures run in place.
    OneThread,
    /// The interface thread of a program that has one: closures go through
    /// the queue.
    Interface(&'static Queue),
    /// The event thread of such a program: closures run in place, and
    /// waiting is a mistake.
    Event,
}

thread_local! {
    // A plain `Cell` of a `Copy` value: it has no destructor, so a
    // thread-local dropped at the thread's end can still ask it.
    static ROLE: Cell<Role> = const { Cell::new(Role::OneThread) };
}

#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used by some features, and platforms")
)]
fn role() -> Role {
    ROLE.with(Cell::get)
}

/// Whether the calling thread is the interface's, and the event loop runs on
/// another.
#[cfg(feature = "windowing")]
pub(crate) fn is_interface_thread() -> bool {
    matches!(role(), Role::Interface(_))
}

/// The calling thread's role, for a test that changes it for a while.
#[cfg(all(test, feature = "gpu-renderer"))]
pub(crate) fn role_for_test() -> Role {
    role()
}

/// Make the calling thread `role`.
#[cfg_attr(
    not(feature = "windowing"),
    allow(dead_code, reason = "only a program with windows has two threads")
)]
pub(crate) fn set_role(role: Role) {
    ROLE.with(|r| r.set(role));
}

/// What the event thread owns of a program with an interface thread, from one
/// run of the queue to the next.
#[derive(Default)]
pub(crate) struct EventHost {
    /// The software surfaces kept for the interface, by key, each with its
    /// window, before which it goes: declared first.
    #[cfg(feature = "windowing")]
    soft_surfaces: std::collections::HashMap<u64, (WindowId, Box<dyn PresentTarget>)>,
    /// The real windows the stand-ins stand for.
    #[cfg(feature = "windowing")]
    windows: std::collections::HashMap<WindowId, Box<dyn Window>>,
    /// The sizes a posted resize was granted at once. winit sends no
    /// `SurfaceResized` for those, so the interface, which could not be
    /// answered, must be sent one for each ([`EventHost::take_resized`]).
    #[cfg(feature = "windowing")]
    resized: Vec<(WindowId, PhysicalSize<u32>)>,
    /// How many sizes each window granted at once to an interface that waited
    /// ([`WindowFacts::grants`]).
    #[cfg(feature = "windowing")]
    grants: std::collections::HashMap<WindowId, u64>,
    /// The windows a thread of their own presents.
    #[cfg(feature = "gpu-renderer")]
    presenters: presenters::Presenters,
    /// The raw surface input, and the pointer lock.
    #[cfg(feature = "windowing")]
    raw: raw::EventRaw,
    #[cfg(feature = "windowing")]
    file_drags: file_drags::FileDrags,
    /// A popup was closed by the command that has just run ([`Queue::run`]).
    #[cfg(feature = "windowing")]
    popup_closed: bool,
}

#[cfg(feature = "windowing")]
impl EventHost {
    /// The sizes granted at once since the last call: each is to reach the
    /// interface as a `SurfaceResized`.
    pub(crate) fn take_resized(&mut self) -> Vec<(WindowId, PhysicalSize<u32>)> {
        std::mem::take(&mut self.resized)
    }

    /// The real window `id`.
    pub(crate) fn window(&self, id: WindowId) -> Option<&dyn Window> {
        self.windows.get(&id).map(|w| &**w)
    }

    /// The facts of the real window `id`, as they are now.
    pub(crate) fn facts(&self, id: WindowId) -> Option<WindowFacts> {
        let mut facts = WindowFacts::read(self.window(id)?);
        facts.grants = self.grants.get(&id).copied().unwrap_or(0);
        Some(facts)
    }

    /// Window `id` granted `size` at once, and the interface waits to hear it:
    /// no event is owed for it, nor for one before. Its presenter is told.
    fn granted_to_waiting(&mut self, id: WindowId, size: PhysicalSize<u32>) {
        *self.grants.entry(id).or_default() += 1;
        self.resized.retain(|(resized, _)| *resized != id);
        self.tell_presenter(id, &winit::event::WindowEvent::SurfaceResized(size));
    }

    /// Window `id` has `event`: tell its presenter thread what concerns it.
    #[cfg_attr(not(feature = "gpu-renderer"), allow(unused_variables))]
    pub(crate) fn tell_presenter(&mut self, id: WindowId, event: &winit::event::WindowEvent) {
        #[cfg(feature = "gpu-renderer")]
        self.presenters.window_event(id, event);
    }

    /// Answer the source of a file drag, whose `event` came for window `id`.
    pub(crate) fn file_drag_event(
        &mut self,
        event_loop: &dyn winit::event_loop::ActiveEventLoop,
        id: WindowId,
        event: &winit::event::WindowEvent,
    ) {
        self.file_drags.window_event(event_loop, id, event);
    }

    fn take_popup_closed(&mut self) -> bool {
        std::mem::take(&mut self.popup_closed)
    }

    /// The real window `id` goes, with what was kept for it.
    fn remove_window(&mut self, id: WindowId) {
        self.soft_surfaces.retain(|_, (window, _)| *window != id);
        self.raw.window_gone(id, &self.windows);
        self.grants.remove(&id);
        self.file_drags.window_gone(id);
        let window = self.windows.remove(&id);
        self.popup_closed |= window
            .as_ref()
            .is_some_and(|w| w.window_type() == winit::window::WindowType::Popup);
        #[cfg(feature = "gpu-renderer")]
        {
            if self.presenters.uses(id) {
                leak(window);
            } else {
                drop(window);
            }
            self.presenters.window_gone(id);
        }
        #[cfg(not(feature = "gpu-renderer"))]
        drop(window);
    }
}

/// `window` stays for good: a presenter thread the GPU driver holds still uses
/// its surface.
#[cfg(feature = "gpu-renderer")]
fn leak(window: Option<Box<dyn Window>>) {
    if let Some(window) = window {
        window.set_visible(false);
        std::mem::forget(window);
    }
}

#[cfg(feature = "gpu-renderer")]
impl Drop for EventHost {
    /// The program is over. The interface gave up on these windows
    /// (`rinch_runtime/closing.rs`), but only on its stand-ins for them.
    fn drop(&mut self) {
        self.soft_surfaces.clear();
        for (id, window) in self.windows.drain() {
            if self.presenters.uses(id) {
                leak(Some(window));
            }
        }
    }
}

/// The event thread's side of the seam, as a closure sent there sees it.
///
/// With one thread it is empty: the caller holds the real objects itself, so
/// what needs a window goes through [`on_window`] and what needs the loop
/// through [`platform`]'s functions, which know both cases.
pub(crate) struct EventSide<'a> {
    #[cfg(feature = "windowing")]
    host: &'a mut EventHost,
    #[cfg(feature = "windowing")]
    event_loop: Option<&'a dyn winit::event_loop::ActiveEventLoop>,
    #[cfg(not(feature = "windowing"))]
    _host: std::marker::PhantomData<&'a mut EventHost>,
}

#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used by some features, and platforms")
)]
impl<'a> EventSide<'a> {
    #[cfg(feature = "windowing")]
    pub(crate) fn new(
        host: &'a mut EventHost,
        event_loop: Option<&'a dyn winit::event_loop::ActiveEventLoop>,
    ) -> Self {
        Self { host, event_loop }
    }

    #[cfg(not(feature = "windowing"))]
    pub(crate) fn new(_host: &'a mut EventHost) -> Self {
        Self {
            _host: std::marker::PhantomData,
        }
    }
}

#[cfg(feature = "windowing")]
impl EventSide<'_> {
    /// [`EventHost::tell_presenter`], as the relay calls it.
    #[cfg(all(test, feature = "gpu-renderer"))]
    pub(crate) fn tell_presenter(&mut self, id: WindowId, event: &winit::event::WindowEvent) {
        self.host.tell_presenter(id, event);
    }

    /// Whether the event loop runs. With one thread it is never known here.
    #[cfg_attr(
        not(feature = "file-dialogs"),
        allow(dead_code, reason = "a blocking dialog asks")
    )]
    pub(crate) fn in_loop(&self) -> bool {
        self.event_loop.is_some()
    }

    /// Keep the software surface `make` makes on window `id`, as `key`'s.
    /// Nothing when the window is gone.
    pub(crate) fn host_soft_surface(
        &mut self,
        id: WindowId,
        key: u64,
        make: impl FnOnce(&dyn Window) -> Box<dyn PresentTarget>,
    ) {
        if let Some(window) = self.host.window(id) {
            let surface = make(window);
            self.host.soft_surfaces.insert(key, (id, surface));
        }
    }

    /// The software surface kept as `key`'s.
    pub(crate) fn soft_surface(&mut self, key: u64) -> Option<&mut dyn PresentTarget> {
        let (_, surface) = self.host.soft_surfaces.get_mut(&key)?;
        Some(&mut **surface)
    }

    pub(crate) fn drop_soft_surface(&mut self, key: u64) {
        self.host.soft_surfaces.remove(&key);
    }

    /// The dialogs that block the interface.
    pub(crate) fn dialogs(&mut self) -> &mut dialogs::Dialogs {
        &mut self.host.raw.dialogs
    }

    /// Tell every presenter thread to stop, and answer what says when each
    /// has.
    #[cfg(feature = "gpu-renderer")]
    pub(crate) fn stop_presenters(
        &mut self,
    ) -> Vec<std::sync::Arc<crate::shell::presenter::Reports>> {
        self.host.presenters.stop_all()
    }

    /// Hide every real window: the process is about to end without the
    /// interface.
    pub(crate) fn hide_windows(&self) {
        for window in self.host.windows.values() {
            window.set_visible(false);
        }
    }
}

/// Run `f` here and now, for a thread that need not send it anywhere.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used by some features, and platforms")
)]
fn in_place<R>(f: impl FnOnce(&mut EventSide<'_>) -> R) -> R {
    let mut host = EventHost::default();
    #[cfg(feature = "windowing")]
    let mut side = EventSide::new(&mut host, None);
    #[cfg(not(feature = "windowing"))]
    let mut side = EventSide::new(&mut host);
    f(&mut side)
}

/// Run `f` on the event thread: at once when this is it, or the program has
/// one thread; posted otherwise, in order with everything else sent there.
/// Never waits. Dropped when the event loop is over.
///
/// The OS's main thread is meant, which is not what
/// `run_on_main_thread` means: that is the interface's.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used by some features, and platforms")
)]
pub(crate) fn on_event_thread(f: impl FnOnce(&mut EventSide<'_>) + Send + 'static) {
    match role() {
        Role::OneThread | Role::Event => in_place(f),
        Role::Interface(queue) => queue.post(f),
    }
}

/// Run `f` on the event thread and wait for its answer: a round trip through
/// the queue [`on_event_thread`] uses, so it comes after everything posted
/// before it. At once, in place, when the program has one thread.
///
/// [`LoopGone`] when the event loop is ending or over, a wait already begun
/// included, so nothing dropped late can hang.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used by some features, and platforms")
)]
pub(crate) fn ask_event_thread<R: Send + 'static>(
    f: impl FnOnce(&mut EventSide<'_>) -> R + Send + 'static,
) -> Result<R, LoopGone> {
    match role() {
        Role::OneThread => Ok(in_place(f)),
        Role::Event => {
            debug_assert!(
                false,
                "the event thread asked itself and would wait for ever: \
                 it may never wait for the interface or for its own queue"
            );
            Ok(in_place(f))
        }
        Role::Interface(queue) => queue.ask(f),
    }
}

/// The calling thread is about to wait for the interface or a presenter: a
/// mistake on the event thread of a program with an interface thread, which
/// then answers neither the desktop nor those it waits for.
#[cfg_attr(not(feature = "gpu-renderer"), allow(dead_code))]
#[track_caller]
pub(crate) fn assert_may_wait() {
    debug_assert!(
        !matches!(role(), Role::Event),
        "the event thread would wait for another of rinch's threads"
    );
}

/// `window`'s new facts, which came with an event: before the event is
/// handled. Nothing for a real window, which knows them. `false` when they are
/// older than what the stand-in knows, which it keeps: a size in that event is
/// not the window's any more.
#[cfg(feature = "windowing")]
pub(crate) fn update_facts(window: &dyn Window, facts: WindowFacts) -> bool {
    match window.cast_ref::<window::HostWindow>() {
        Some(stand_in) => stand_in.update(facts),
        None => true,
    }
}

/// Run `f` with the real window behind `window`: directly on a real one, on
/// the event thread for a stand-in ([`on_event_thread`]). Nothing happens
/// when a stand-in's window is gone.
#[cfg(feature = "windowing")]
pub(crate) fn on_window(window: &dyn Window, f: impl FnOnce(&dyn Window) + Send + 'static) {
    match window.cast_ref::<window::HostWindow>() {
        Some(stand_in) => stand_in.post(f),
        None => f(window),
    }
}

/// [`on_window`], waiting for the answer. [`LoopGone`] when there is no real
/// window left to ask.
#[cfg(feature = "windowing")]
pub(crate) fn ask_window<R: Send + 'static>(
    window: &dyn Window,
    f: impl FnOnce(&dyn Window) -> R + Send + 'static,
) -> Result<R, LoopGone> {
    match window.cast_ref::<window::HostWindow>() {
        Some(stand_in) => stand_in.ask(f),
        None => Ok(f(window)),
    }
}

/// [`ask_window`] for a call that asks for a new surface size: `f` answers the
/// size winit granted at once, as `request_surface_size` does, or `None` when
/// a `SurfaceResized` will bring it. A stand-in waits for the answer too: the
/// frame that follows is drawn for the new size, and at the old one it would be
/// stretched.
#[cfg(feature = "windowing")]
pub(crate) fn resize_window(
    window: &dyn Window,
    f: impl FnOnce(&dyn Window) -> Option<PhysicalSize<u32>> + Send + 'static,
) -> Option<PhysicalSize<u32>> {
    match window.cast_ref::<window::HostWindow>() {
        Some(stand_in) => stand_in.resize(f),
        None => f(window),
    }
}
