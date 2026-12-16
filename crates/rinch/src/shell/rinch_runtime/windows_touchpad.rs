//! A Windows precision touchpad's scrolling, through DirectManipulation
//! (#3658).
//!
//! winit's win32 backend reads a precision touchpad's two-finger scroll as
//! the `WM_MOUSEWHEEL` the system makes of it: fractional `LineDelta`s with
//! no phase, so rinch can neither track the fingers in pixels nor tell when
//! they lift, and a snap container steps a line at a time. Chromium gets
//! the touchpad from DirectManipulation instead
//! (`content/browser/renderer_host/direct_manipulation_helper_win.cc` and
//! `direct_manipulation_event_handler_win.cc`), and this module does what
//! they do:
//!
//! - Each window gets a DirectManipulation viewport (translation on both
//!   axes with rails and inertia, and scaling), updated manually.
//! - The system asks the window about each new touchpad contact with
//!   `DM_POINTERHITTEST`; for a `PT_TOUCHPAD` pointer the viewport takes the
//!   contact (`SetContact`), and the system sends no wheel messages for it.
//! - While an interaction runs, a 16 ms window timer calls the update
//!   manager's `Update`, which reports the viewport's status and its
//!   content's transform.
//! - A status of `RUNNING` is the fingers' gesture, `INERTIA` the coast the
//!   system runs after a flick, `READY` the end, when the content transform
//!   is reset (`ZoomToRect`). Each change of the transform's translation is
//!   a pixel scroll; a change of its scale is a pinch.
//!
//! What it reports is what winit reports for a macOS trackpad: a
//! `WindowEvent::MouseWheel` with a `PixelDelta`, `ScrollSource::Finger` or
//! `Momentum` and the phase, and a `WindowEvent::PinchGesture`. They are
//! queued here, in the window procedure, and the shell hands them to the
//! window as winit's own events at the end of the turn
//! ([`take_events`]).
//!
//! **Untested.** No Windows machine runs rinch's tests: this is written
//! from Microsoft's DirectManipulation documentation and Chromium's use of
//! it, and compile-checked for `x86_64-pc-windows-msvc`. A system where
//! DirectManipulation cannot be created (no COM, Windows before 10) keeps
//! winit's wheel messages.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::DirectManipulation::{
    DIRECTMANIPULATION_CONFIGURATION_INTERACTION, DIRECTMANIPULATION_CONFIGURATION_RAILS_X,
    DIRECTMANIPULATION_CONFIGURATION_RAILS_Y, DIRECTMANIPULATION_CONFIGURATION_SCALING,
    DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_INERTIA,
    DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X, DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y,
    DIRECTMANIPULATION_INERTIA, DIRECTMANIPULATION_INTERACTION_BEGIN,
    DIRECTMANIPULATION_INTERACTION_END, DIRECTMANIPULATION_INTERACTION_TYPE,
    DIRECTMANIPULATION_READY, DIRECTMANIPULATION_RUNNING, DIRECTMANIPULATION_STATUS,
    DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE, DirectManipulationManager,
    IDirectManipulationContent, IDirectManipulationInteractionEventHandler,
    IDirectManipulationInteractionEventHandler_Impl, IDirectManipulationManager,
    IDirectManipulationUpdateManager, IDirectManipulationViewport, IDirectManipulationViewport2,
    IDirectManipulationViewportEventHandler, IDirectManipulationViewportEventHandler_Impl,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Input::Pointer::GetPointerType;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    DM_POINTERHITTEST, GetClientRect, IsWindow, KillTimer, POINTER_INPUT_TYPE, PT_TOUCHPAD,
    SetTimer, WM_NCDESTROY, WM_SIZE, WM_TIMER,
};
use windows::core::{Ref, implement};
use winit::event::{MouseScrollDelta, ScrollSource, TouchPhase, WindowEvent};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

/// The subclass's id, and its update timer's.
const SUBCLASS_ID: usize = 0x7269_6e63; // "rinc"
const TIMER_ID: usize = 0x7269_6e64;
/// The update pump's period while an interaction runs: a frame of 60 Hz
/// (Chromium updates on each compositor frame).
const PUMP_MS: u32 = 16;

/// One window's DirectManipulation objects.
struct Entry {
    hwnd: isize,
    manager: IDirectManipulationManager,
    update: IDirectManipulationUpdateManager,
    viewport: IDirectManipulationViewport,
    handler: IDirectManipulationViewportEventHandler,
    cookie: u32,
}

thread_local! {
    // Window procedures run on the window's thread, the one that created it:
    // rinch's main thread.
    static ENTRIES: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    /// DirectManipulation cannot run on this thread (no COM apartment of its
    /// own, no manager): no window gets it, and none is tried again.
    static UNAVAILABLE: Cell<bool> = const { Cell::new(false) };
    /// Live windows it could not be set up for, not tried again (a window
    /// that is gone is dropped from the list at the next failure).
    static FAILED: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    static QUEUE: RefCell<Vec<(WindowId, WindowEvent)>> = const { RefCell::new(Vec::new()) };
}

fn hwnd_of(window: &dyn Window) -> Option<isize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// Give `window` a DirectManipulation viewport, once: called for each event
/// a window gets, so every window the shell makes has one from its first.
pub(crate) fn ensure(window: &dyn Window) {
    if UNAVAILABLE.get() {
        return;
    }
    let Some(hwnd) = hwnd_of(window) else { return };
    let known = ENTRIES.with_borrow(|e| e.iter().any(|e| e.hwnd == hwnd))
        || FAILED.with_borrow(|f| f.contains(&hwnd));
    if known {
        return;
    }
    // SAFETY: `hwnd` is a live window of this thread (winit's), and every
    // call below is made on this thread.
    match unsafe { install(hwnd) } {
        Ok(entry) => ENTRIES.with_borrow_mut(|e| e.push(entry)),
        Err(Failure::Thread(e)) => {
            log::debug!("DirectManipulation unavailable ({e}): touchpads scroll by wheel messages");
            UNAVAILABLE.set(true);
        }
        Err(Failure::Window(e)) => {
            log::debug!("DirectManipulation failed for a window ({e}): its wheel messages");
            FAILED.with_borrow_mut(|f| {
                // SAFETY: `IsWindow` takes any handle, live or not.
                f.retain(|&h| unsafe { IsWindow(Some(HWND(h as *mut _))) }.as_bool());
                f.push(hwnd);
            });
        }
    }
}

/// The touchpad's scrolls and pinches queued since the last call, as winit's
/// events for their windows. The shell hands them over at the end of the
/// loop's turn (`about_to_wait`), after the turn's other input; while Windows
/// runs a modal loop of its own (a window being moved or resized by its
/// frame) they wait for it to end.
pub(crate) fn take_events() -> Vec<(WindowId, WindowEvent)> {
    QUEUE.with_borrow_mut(std::mem::take)
}

/// Why [`install`] failed: for every window of the thread, or for this one.
enum Failure {
    Thread(windows::core::Error),
    Window(windows::core::Error),
}

unsafe fn install(raw: isize) -> Result<Entry, Failure> {
    let hwnd = HWND(raw as *mut _);
    // COM on this thread, single-threaded: winit's OLE drag and drop has
    // initialised it already (`S_FALSE`), or this does, for the thread's
    // life. A thread the app put in the multithreaded apartment first
    // (`RPC_E_CHANGED_MODE`) could get the callbacks on other threads, which
    // this module's thread-locals cannot take: it keeps the wheel messages.
    let joined = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if joined.is_err() {
        return Err(Failure::Thread(joined.into()));
    }
    let manager: IDirectManipulationManager =
        unsafe { CoCreateInstance(&DirectManipulationManager, None, CLSCTX_INPROC_SERVER) }
            .map_err(Failure::Thread)?;
    let window = |e| Failure::Window(e);
    let update: IDirectManipulationUpdateManager =
        unsafe { manager.GetUpdateManager() }.map_err(window)?;
    let viewport: IDirectManipulationViewport =
        unsafe { manager.CreateViewport(None, hwnd) }.map_err(window)?;
    let configuration = DIRECTMANIPULATION_CONFIGURATION_INTERACTION
        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X
        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y
        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_INERTIA
        | DIRECTMANIPULATION_CONFIGURATION_RAILS_X
        | DIRECTMANIPULATION_CONFIGURATION_RAILS_Y
        | DIRECTMANIPULATION_CONFIGURATION_SCALING;
    let configured = unsafe {
        viewport
            .ActivateConfiguration(configuration)
            .and_then(|()| {
                viewport.SetViewportOptions(DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE)
            })
    };
    if let Err(e) = configured {
        // SAFETY: the viewport this call made, never enabled.
        let _ = unsafe { viewport.Abandon() };
        return Err(window(e));
    }
    let handler: IDirectManipulationViewportEventHandler = Handler {
        hwnd: raw,
        gesture: Cell::new(Gesture::None),
        last: Cell::new(Transform::IDENTITY),
    }
    .into();
    let cookie = match unsafe { viewport.AddEventHandler(Some(hwnd), &handler) } {
        Ok(cookie) => cookie,
        Err(e) => {
            // SAFETY: as above.
            let _ = unsafe { viewport.Abandon() };
            return Err(window(e));
        }
    };
    let started = unsafe {
        viewport
            .SetViewportRect(&client_rect(hwnd))
            .and_then(|()| manager.Activate(hwnd))
            .and_then(|()| viewport.Enable())
            .and_then(|()| update.Update(None))
            .and_then(|()| {
                // SAFETY: the subclass is removed at `WM_NCDESTROY`, before
                // the window is gone; `subclass_proc` touches only this
                // module's thread-locals.
                if SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0).as_bool() {
                    Ok(())
                } else {
                    Err(windows::core::Error::from_thread())
                }
            })
    };
    if let Err(e) = started {
        // SAFETY: undoing what this call did, on this thread.
        unsafe {
            let _ = viewport.RemoveEventHandler(cookie);
            let _ = viewport.Abandon();
            let _ = manager.Deactivate(hwnd);
        }
        return Err(window(e));
    }
    Ok(Entry {
        hwnd: raw,
        manager,
        update,
        viewport,
        handler,
        cookie,
    })
}

/// The window's client area, the viewport's rect (Chromium's
/// `SetSizeInPixels`); a 1000 px square while it has none.
fn client_rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: `hwnd` is this thread's live window.
    if unsafe { GetClientRect(hwnd, &mut r) }.is_err() || r.right <= r.left || r.bottom <= r.top {
        r = RECT {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 1000,
        };
    }
    r
}

/// A COM pointer of `raw`'s entry, cloned out so nothing is borrowed while
/// DirectManipulation calls back.
fn with_entry<T>(raw: isize, f: impl FnOnce(&Entry) -> T) -> Option<T> {
    ENTRIES.with_borrow(|e| e.iter().find(|e| e.hwnd == raw).map(f))
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let raw = hwnd.0 as isize;
    match msg {
        // A new contact: the touchpad's goes to the viewport
        // (`OnPointerHitTest`). `GET_POINTERID_WPARAM` is the low word.
        DM_POINTERHITTEST => {
            let pointer = (wparam.0 & 0xffff) as u32;
            let mut kind = POINTER_INPUT_TYPE::default();
            // SAFETY: `kind` outlives the call.
            if unsafe { GetPointerType(pointer, &mut kind) }.is_ok() && kind == PT_TOUCHPAD {
                if let Some(viewport) = with_entry(raw, |e| e.viewport.clone()) {
                    // SAFETY: a live viewport of this thread.
                    let _ = unsafe { viewport.SetContact(pointer) };
                }
            }
        }
        WM_TIMER if wparam.0 == TIMER_ID => {
            if let Some(update) = with_entry(raw, |e| e.update.clone()) {
                // "Simulate 1 frame": the viewport's callbacks run inside.
                // SAFETY: a live update manager of this thread.
                let _ = unsafe { update.Update(None) };
            }
            return LRESULT(0);
        }
        WM_SIZE => {
            if let Some(viewport) = with_entry(raw, |e| e.viewport.clone()) {
                // SAFETY: a live viewport of this thread.
                unsafe {
                    let _ = viewport.Stop();
                    let _ = viewport.SetViewportRect(&client_rect(hwnd));
                }
            }
        }
        WM_NCDESTROY => {
            let entry = ENTRIES.with_borrow_mut(|e| {
                e.iter()
                    .position(|e| e.hwnd == raw)
                    .map(|i| e.swap_remove(i))
            });
            if let Some(entry) = entry {
                // SAFETY: the window still exists until this message is done.
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_ID);
                    // The handler first, so the stop reports nothing for a
                    // window that is going.
                    let _ = entry.viewport.RemoveEventHandler(entry.cookie);
                    let _ = entry.viewport.Stop();
                    let _ = entry.viewport.Abandon();
                    let _ = entry.manager.Deactivate(hwnd);
                }
                drop(entry.handler);
            }
            FAILED.with_borrow_mut(|f| f.retain(|&h| h != raw));
            // SAFETY: removing this module's own subclass.
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID) };
        }
        _ => {}
    }
    // SAFETY: the next procedure in the chain, with the message as it came.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Where the touchpad's gesture is (Chromium's `GestureState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gesture {
    None,
    /// Fingers moving, translating.
    Scroll,
    /// Fingers moving, scaling.
    Pinch,
    /// The coast after a flick.
    Fling,
}

/// The content transform's translation (physical px) and scale.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Transform {
    x: f32,
    y: f32,
    scale: f32,
}

impl Transform {
    const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        scale: 1.0,
    };
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

/// The viewport's event handler: status changes and content updates become
/// winit's events, queued for the window.
#[implement(
    IDirectManipulationViewportEventHandler,
    IDirectManipulationInteractionEventHandler
)]
struct Handler {
    hwnd: isize,
    gesture: Cell<Gesture>,
    last: Cell<Transform>,
}

impl Handler {
    fn push(&self, event: WindowEvent) {
        let id = WindowId::from_raw(self.hwnd as usize);
        QUEUE.with_borrow_mut(|q| q.push((id, event)));
    }

    /// A scroll's event: `delta` physical px (winit's sign: positive moves
    /// the content right and down, as the fingers do).
    fn scroll(&self, source: ScrollSource, phase: TouchPhase, delta: (f32, f32)) {
        self.push(WindowEvent::MouseWheel {
            device_id: None,
            delta: MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(
                f64::from(delta.0),
                f64::from(delta.1),
            )),
            phase,
            source,
        });
    }

    fn pinch(&self, phase: TouchPhase, delta: f64) {
        self.push(WindowEvent::PinchGesture {
            device_id: None,
            delta,
            phase,
        });
    }

    /// End whatever gesture runs.
    fn end(&self) {
        match self.gesture.replace(Gesture::None) {
            Gesture::Scroll => self.scroll(ScrollSource::Finger, TouchPhase::Ended, (0.0, 0.0)),
            Gesture::Fling => self.scroll(ScrollSource::Momentum, TouchPhase::Ended, (0.0, 0.0)),
            Gesture::Pinch => self.pinch(TouchPhase::Ended, 0.0),
            Gesture::None => {}
        }
    }
}

impl IDirectManipulationViewportEventHandler_Impl for Handler_Impl {
    fn OnViewportStatusChanged(
        &self,
        viewport: Ref<IDirectManipulationViewport>,
        current: DIRECTMANIPULATION_STATUS,
        previous: DIRECTMANIPULATION_STATUS,
    ) -> windows::core::Result<()> {
        if current == previous {
            return Ok(());
        }
        if current == DIRECTMANIPULATION_INERTIA {
            // The fingers flicked and lifted: the coast begins.
            if self.gesture.get() == Gesture::Scroll {
                self.scroll(ScrollSource::Finger, TouchPhase::Ended, (0.0, 0.0));
                self.scroll(ScrollSource::Momentum, TouchPhase::Started, (0.0, 0.0));
                self.gesture.set(Gesture::Fling);
            }
        } else if current == DIRECTMANIPULATION_RUNNING {
            // Fingers down again during a coast end it; the next content
            // update begins their gesture.
            if previous == DIRECTMANIPULATION_INERTIA {
                self.end();
            }
        } else if current == DIRECTMANIPULATION_READY {
            self.end();
            // Put the content back where it started, for the next gesture.
            if self.last.replace(Transform::IDENTITY) != Transform::IDENTITY
                && let Some(viewport) = viewport.as_ref()
            {
                let r = client_rect(HWND(self.hwnd as *mut _));
                // SAFETY: the viewport calling back, on this thread.
                let _ = unsafe {
                    viewport.ZoomToRect(
                        r.left as f32,
                        r.top as f32,
                        r.right as f32,
                        r.bottom as f32,
                        false,
                    )
                };
            }
        }
        Ok(())
    }

    fn OnViewportUpdated(
        &self,
        _viewport: Ref<IDirectManipulationViewport>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnContentUpdated(
        &self,
        _viewport: Ref<IDirectManipulationViewport>,
        content: Ref<IDirectManipulationContent>,
    ) -> windows::core::Result<()> {
        let Some(content) = content.as_ref() else {
            return Ok(());
        };
        let mut m = [0.0f32; 6];
        // SAFETY: the content calling back, on this thread.
        unsafe { content.GetContentTransform(&mut m)? };
        let now = Transform {
            x: m[4],
            y: m[5],
            scale: m[0],
        };
        // The system sends a scale of 0 at times; it is no transform.
        if now.scale == 0.0 {
            return Ok(());
        }
        let last = self.last.replace(now);
        if near(now.scale, last.scale) && near(now.x, last.x) && near(now.y, last.y) {
            return Ok(());
        }
        let delta = (now.x - last.x, now.y - last.y);
        let scaled = !near(now.scale, last.scale);
        match self.gesture.get() {
            Gesture::None | Gesture::Scroll if scaled => {
                // Scaling: a pinch from here on (as Chromium turns a scroll
                // into a pinch once the scale moves).
                if self.gesture.replace(Gesture::Pinch) == Gesture::Scroll {
                    self.scroll(ScrollSource::Finger, TouchPhase::Ended, (0.0, 0.0));
                }
                self.pinch(TouchPhase::Started, f64::from(now.scale / last.scale) - 1.0);
            }
            Gesture::Pinch => {
                self.pinch(TouchPhase::Moved, f64::from(now.scale / last.scale) - 1.0);
            }
            Gesture::None => {
                self.gesture.set(Gesture::Scroll);
                self.scroll(ScrollSource::Finger, TouchPhase::Started, (0.0, 0.0));
                self.scroll(ScrollSource::Finger, TouchPhase::Moved, delta);
            }
            Gesture::Scroll => self.scroll(ScrollSource::Finger, TouchPhase::Moved, delta),
            Gesture::Fling => self.scroll(ScrollSource::Momentum, TouchPhase::Moved, delta),
        }
        Ok(())
    }
}

impl IDirectManipulationInteractionEventHandler_Impl for Handler_Impl {
    fn OnInteraction(
        &self,
        _viewport: Ref<IDirectManipulationViewport2>,
        interaction: DIRECTMANIPULATION_INTERACTION_TYPE,
    ) -> windows::core::Result<()> {
        let hwnd = HWND(self.hwnd as *mut _);
        // SAFETY: this thread's live window; the timer is its own.
        unsafe {
            if interaction == DIRECTMANIPULATION_INTERACTION_BEGIN {
                SetTimer(Some(hwnd), TIMER_ID, PUMP_MS, None);
            } else if interaction == DIRECTMANIPULATION_INTERACTION_END {
                let _ = KillTimer(Some(hwnd), TIMER_ID);
            }
        }
        Ok(())
    }
}
