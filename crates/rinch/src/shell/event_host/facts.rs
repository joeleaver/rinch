//! What the interface knows of the OS's windows and event loop without
//! asking: copies the event thread takes and sends with the events that
//! change them, so a fact is as old as the last event the interface handled
//! and never contradicts it.

use std::borrow::Cow;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use winit::dpi::{LogicalPosition, LogicalSize, PhysicalInsets, PhysicalPosition, PhysicalSize};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::monitor::{Fullscreen, MonitorHandle, MonitorHandleProvider, VideoMode};
use winit::window::{
    ImeCapabilities, Theme, Window, WindowButtons, WindowId, WindowPositioner, WindowType,
};

use super::platform::{self, WindowSystem};
use crate::shell::layer_shell::WindowSurfaceKind;
use crate::shell::overlay_window::Backend;

/// What never changes in a window's life.
#[derive(Clone, Copy, Debug)]
pub(super) struct Identity {
    pub(super) id: WindowId,
    pub(super) window_type: WindowType,
    /// Which windowing system it is a window of.
    pub(super) system: WindowSystem,
    /// Whether it is a toplevel or a layer surface.
    pub(super) surface_kind: WindowSurfaceKind,
    /// Its HWND, on Windows: a plain number, which any thread may hold.
    pub(super) hwnd: Option<isize>,
}

impl Identity {
    pub(super) fn read(window: &dyn Window) -> Self {
        Self {
            id: window.id(),
            window_type: window.window_type(),
            system: platform::window_system_of(window),
            surface_kind: platform::surface_kind_of(window),
            hwnd: platform::win32_hwnd(window),
        }
    }
}

/// A window's state as the OS has it: what a user, a window manager or a
/// compositor may change at any moment.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WindowFacts {
    pub(super) scale: f64,
    pub(super) surface_size: PhysicalSize<u32>,
    pub(super) surface_position: PhysicalPosition<i32>,
    /// winit's `outer_position`; `None` where the backend has none.
    pub(super) outer_position: Option<PhysicalPosition<i32>>,
    /// The frame's corner as rinch reads it
    /// ([`platform::outer_position`]): X11's differs from winit's.
    pub(super) frame_position: Option<PhysicalPosition<i32>>,
    pub(super) outer_size: PhysicalSize<u32>,
    pub(super) safe_area: PhysicalInsets<u32>,
    pub(super) visible: Option<bool>,
    pub(super) minimized: Option<bool>,
    pub(super) maximized: bool,
    pub(super) fullscreen: Option<Fullscreen>,
    pub(super) focused: bool,
    pub(super) theme: Option<Theme>,
    /// The `MonitorHandle::id` of the monitor it is on; the monitor itself
    /// is in the loop's facts.
    pub(super) monitor: Option<u128>,
    /// How many sizes the window had granted the interface at once when these
    /// were read (`HostWindow::resize`): the interface knows of each before
    /// the mail does, so facts with a lower count are older than its own.
    pub(super) grants: u64,
}

impl WindowFacts {
    /// Read the real `window`, on the event thread.
    pub(crate) fn read(window: &dyn Window) -> Self {
        Self {
            scale: window.scale_factor(),
            surface_size: window.surface_size(),
            surface_position: window.surface_position(),
            outer_position: window.outer_position().ok(),
            frame_position: platform::outer_position(window),
            outer_size: window.outer_size(),
            safe_area: window.safe_area(),
            visible: window.is_visible(),
            minimized: window.is_minimized(),
            maximized: window.is_maximized(),
            fullscreen: window.fullscreen().map(|f| match f {
                Fullscreen::Exclusive(m, mode) => Fullscreen::Exclusive(snapshot(&m), mode),
                Fullscreen::Borderless(m) => Fullscreen::Borderless(m.as_ref().map(snapshot)),
                other => other,
            }),
            focused: window.has_focus(),
            theme: window.theme(),
            monitor: window.current_monitor().map(|m| m.id()),
            grants: 0,
        }
    }
}

/// What only the interface changes, so it knows it without being told: the
/// window's answer when it was made, then whatever was last asked.
#[derive(Clone, Debug)]
pub(super) struct Settings {
    pub(super) title: String,
    pub(super) resizable: bool,
    pub(super) decorated: bool,
    pub(super) buttons: WindowButtons,
    pub(super) increments: Option<PhysicalSize<u32>>,
    pub(super) positioner: WindowPositioner,
    pub(super) ime: Option<ImeCapabilities>,
}

impl Settings {
    pub(super) fn read(window: &dyn Window) -> Self {
        Self {
            title: window.title(),
            resizable: window.is_resizable(),
            decorated: window.is_decorated(),
            buttons: window.enabled_buttons(),
            increments: window.surface_resize_increments(),
            positioner: window.positioner(),
            ime: window.ime_capabilities(),
        }
    }
}

/// The connected monitors, which every window's stand-in and the loop's
/// share.
#[derive(Clone, Debug, Default)]
pub(crate) struct Monitors {
    pub(super) all: Vec<MonitorHandle>,
    pub(super) primary: Option<MonitorHandle>,
}

/// [`Monitors`], replaced whole when the OS says they changed.
#[derive(Clone, Debug, Default)]
pub(super) struct SharedMonitors(Arc<Mutex<Monitors>>);

impl SharedMonitors {
    pub(super) fn set(&self, monitors: Monitors) {
        *self.lock() = monitors;
    }

    fn lock(&self) -> MutexGuard<'_, Monitors> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn get(&self) -> Monitors {
        self.lock().clone()
    }

    pub(super) fn by_id(&self, id: u128) -> Option<MonitorHandle> {
        self.lock().all.iter().find(|m| m.id() == id).cloned()
    }
}

/// The windows the interface wants painted. Its own loop delivers each as a
/// `RedrawRequested`, so that asking is no trip to the event thread. Any
/// thread may ask, as with winit's own windows: a worker does that has drawn a
/// surface's frame. So asking wakes the loop ([`Redraws::wake_with`]).
#[derive(Clone, Default)]
pub(crate) struct Redraws(Arc<RedrawsInner>);

#[derive(Default)]
struct RedrawsInner {
    asked: Mutex<Vec<WindowId>>,
    wake: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for Redraws {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Redraws").field(&*self.lock()).finish()
    }
}

impl Redraws {
    fn lock(&self) -> MutexGuard<'_, Vec<WindowId>> {
        self.0.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What wakes the loop that delivers them. Called with nothing locked.
    pub(crate) fn wake_with(&self, wake: impl Fn() + Send + Sync + 'static) {
        let _ = self.0.wake.set(Box::new(wake));
    }

    /// `window` is to be painted, once however often it is asked.
    pub(crate) fn ask(&self, window: WindowId) {
        {
            let mut asked = self.lock();
            if asked.contains(&window) {
                return;
            }
            asked.push(window);
        }
        if let Some(wake) = self.0.wake.get() {
            wake();
        }
    }

    pub(crate) fn is_waiting(&self) -> bool {
        !self.lock().is_empty()
    }

    pub(crate) fn take(&self) -> Vec<WindowId> {
        std::mem::take(&mut *self.lock())
    }
}

/// What the interface knows of the event loop.
#[derive(Clone, Debug)]
pub(crate) struct LoopFacts {
    pub(super) backend: Backend,
    /// The interfaces the Wayland compositor's registry offers.
    pub(super) wayland_interfaces: Vec<String>,
    pub(super) system_theme: Option<Theme>,
    pub(super) monitors: Monitors,
    pub(super) proxy: EventLoopProxy,
    pub(super) display: OwnedDisplayHandle,
}

impl LoopFacts {
    /// Read the real `event_loop`, on the event thread.
    pub(crate) fn read(event_loop: &dyn ActiveEventLoop) -> Self {
        Self {
            backend: platform::backend_of(event_loop),
            wayland_interfaces: platform::wayland_interfaces(event_loop),
            system_theme: event_loop.system_theme(),
            monitors: Monitors {
                all: event_loop
                    .available_monitors()
                    .map(|m| snapshot(&m))
                    .collect(),
                primary: event_loop.primary_monitor().as_ref().map(snapshot),
            },
            proxy: event_loop.create_proxy(),
            display: event_loop.owned_display_handle(),
        }
    }
}

/// A monitor as it was when it was read: any thread may ask it.
#[derive(Clone, Debug)]
pub(super) struct HostMonitor {
    id: u128,
    native_id: u64,
    name: Option<String>,
    position: Option<PhysicalPosition<i32>>,
    scale: f64,
    current: Option<VideoMode>,
    modes: Vec<VideoMode>,
    /// [`platform::monitor_logical_rect`].
    pub(super) logical: Option<(LogicalPosition<i32>, LogicalSize<i32>)>,
}

impl MonitorHandleProvider for HostMonitor {
    fn id(&self) -> u128 {
        self.id
    }
    fn native_id(&self) -> u64 {
        self.native_id
    }
    fn name(&self) -> Option<Cow<'_, str>> {
        self.name.as_deref().map(Cow::Borrowed)
    }
    fn position(&self) -> Option<PhysicalPosition<i32>> {
        self.position
    }
    fn scale_factor(&self) -> f64 {
        self.scale
    }
    fn current_video_mode(&self) -> Option<VideoMode> {
        self.current
    }
    fn video_modes(&self) -> Box<dyn Iterator<Item = VideoMode>> {
        Box::new(self.modes.clone().into_iter())
    }
}

/// `monitor` as a [`HostMonitor`].
pub(super) fn snapshot(monitor: &MonitorHandle) -> MonitorHandle {
    MonitorHandle(Arc::new(HostMonitor {
        id: monitor.id(),
        native_id: monitor.native_id(),
        name: monitor.name().map(Cow::into_owned),
        position: monitor.position(),
        scale: monitor.scale_factor(),
        current: monitor.current_video_mode(),
        modes: monitor.video_modes().collect(),
        logical: platform::monitor_logical_rect(monitor),
    }))
}

/// `fullscreen` with the OS's own monitors in it: a backend cannot use a
/// [`HostMonitor`]. On the event thread. A monitor that is gone leaves the
/// choice to the OS, or `None` for an exclusive mode, which needs one.
pub(super) fn real_fullscreen(
    fullscreen: Fullscreen,
    mut connected: impl Iterator<Item = MonitorHandle>,
) -> Option<Fullscreen> {
    let mut real = |m: MonitorHandle| match m.cast_ref::<HostMonitor>() {
        Some(host) => connected.find(|c| c.id() == host.id),
        None => Some(m),
    };
    Some(match fullscreen {
        Fullscreen::Exclusive(m, mode) => Fullscreen::Exclusive(real(m)?, mode),
        Fullscreen::Borderless(m) => Fullscreen::Borderless(m.and_then(real)),
        other => other,
    })
}
