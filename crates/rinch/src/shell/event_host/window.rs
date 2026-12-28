//! The interface thread's stand-in for a winit window.

use std::sync::{Mutex, MutexGuard, PoisonError};

use winit::cursor::Cursor;
use winit::dpi::{PhysicalInsets, PhysicalPosition, PhysicalSize, Position, Size};
use winit::error::{NotSupportedError, RequestError};
use winit::icon::Icon;
use winit::monitor::{Fullscreen, MonitorHandle};
use winit::raw_window_handle as rwh_06;
use winit::window::*;

use super::facts::{Identity, Redraws, Settings, SharedMonitors, WindowFacts, real_fullscreen};
use super::platform::WindowSystem;
use super::{LoopGone, Queue};
use crate::shell::layer_shell::WindowSurfaceKind;

/// A window that lives on the event thread, as the interface thread holds it.
///
/// - A question about the window's state is answered from its [`WindowFacts`]:
///   as old as the last event the interface handled.
/// - What only the interface changes (the title, whether it can be resized)
///   answers what was last asked.
/// - A change is posted. One whose failure the caller must know (the pointer
///   grab, the cursor's place, hit testing) is a round trip.
/// - The raw handles answer `Unavailable`: whoever needs one runs on the event
///   thread ([`super::ask_window`]).
///
/// Dropping it drops the real window, on the event thread.
#[derive(Debug)]
pub(crate) struct HostWindow {
    queue: &'static Queue,
    identity: Identity,
    monitors: SharedMonitors,
    redraws: Redraws,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    facts: WindowFacts,
    settings: Settings,
}

/// Everything a stand-in is made of, read from the real window on the event
/// thread.
#[derive(Debug)]
pub(super) struct Parts {
    identity: Identity,
    facts: WindowFacts,
    settings: Settings,
}

impl Parts {
    pub(super) fn read(window: &dyn Window) -> Self {
        Self {
            identity: Identity::read(window),
            facts: WindowFacts::read(window),
            settings: Settings::read(window),
        }
    }
}

impl HostWindow {
    pub(super) fn new(
        queue: &'static Queue,
        parts: Parts,
        monitors: SharedMonitors,
        redraws: Redraws,
    ) -> Self {
        Self {
            queue,
            identity: parts.identity,
            monitors,
            redraws,
            state: Mutex::new(State {
                facts: parts.facts,
                settings: parts.settings,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The facts that came with an event, before the event is handled. `false`,
    /// and nothing changes, when they were read before a size this stand-in was
    /// granted since.
    pub(crate) fn update(&self, facts: WindowFacts) -> bool {
        let mut state = self.state();
        let news = facts.grants >= state.facts.grants;
        if news {
            state.facts = facts;
        }
        news
    }

    pub(super) fn system(&self) -> WindowSystem {
        self.identity.system
    }

    pub(super) fn surface_kind(&self) -> WindowSurfaceKind {
        self.identity.surface_kind
    }

    pub(super) fn hwnd(&self) -> Option<isize> {
        self.identity.hwnd
    }

    pub(super) fn frame_position(&self) -> Option<PhysicalPosition<i32>> {
        self.state().facts.frame_position
    }

    /// Run `f` with the real window, on the event thread.
    pub(super) fn post(&self, f: impl FnOnce(&dyn Window) + Send + 'static) {
        let id = self.identity.id;
        self.queue.post(move |side| {
            if let Some(window) = side.host.windows.get(&id) {
                f(&**window);
            }
        });
    }

    /// [`Self::post`] for a popup's new place, which [`Window::positioner`]
    /// answers from now on.
    #[cfg(freedesktop)]
    pub(super) fn reposition(
        &self,
        positioner: WindowPositioner,
        f: impl FnOnce(&dyn Window) + Send + 'static,
    ) {
        self.state().settings.positioner = positioner;
        self.post(f);
    }

    /// [`Self::post`], waiting for the answer.
    pub(super) fn ask<R: Send + 'static>(
        &self,
        f: impl FnOnce(&dyn Window) -> R + Send + 'static,
    ) -> Result<R, LoopGone> {
        let id = self.identity.id;
        self.queue
            .ask(move |side| side.host.windows.get(&id).map(|w| f(&**w)))?
            .ok_or(LoopGone)
    }

    /// [`Self::post`] for a change of size: one granted at once is noted for
    /// the event thread to send.
    pub(super) fn post_resize(
        &self,
        f: impl FnOnce(&dyn Window) -> Option<PhysicalSize<u32>> + Send + 'static,
    ) {
        let id = self.identity.id;
        self.queue.post(move |side| {
            let granted = side.host.windows.get(&id).and_then(|w| f(&**w));
            if let Some(size) = granted {
                side.host.resized.push((id, size));
            }
        });
    }

    /// [`Self::ask`] for a change of size: the stand-in has one granted at once
    /// from here on, whatever mail is still on its way
    /// ([`WindowFacts::grants`]), and no event comes for it.
    pub(super) fn resize(
        &self,
        f: impl FnOnce(&dyn Window) -> Option<PhysicalSize<u32>> + Send + 'static,
    ) -> Option<PhysicalSize<u32>> {
        let id = self.identity.id;
        let (size, facts) = self
            .queue
            .ask(move |side| {
                let size = f(side.host.window(id)?)?;
                side.host.granted_to_waiting(id, size);
                Some((size, side.host.facts(id)?))
            })
            .ok()??;
        self.update(facts);
        Some(size)
    }

    /// A round trip whose own failure is the call's.
    fn request(
        &self,
        f: impl FnOnce(&dyn Window) -> Result<(), RequestError> + Send + 'static,
    ) -> Result<(), RequestError> {
        self.ask(f)
            .unwrap_or_else(|LoopGone| Err(NotSupportedError::new("the window is gone").into()))
    }
}

impl Drop for HostWindow {
    fn drop(&mut self) {
        let id = self.identity.id;
        self.queue.post(move |side| {
            // The real window goes here, on its own thread, and after
            // everything that was asked of it.
            side.host.remove_window(id);
        });
    }
}

impl Window for HostWindow {
    fn window_type(&self) -> WindowType {
        self.identity.window_type
    }
    fn positioner(&self) -> WindowPositioner {
        self.state().settings.positioner
    }
    fn set_positioner(&self, positioner: WindowPositioner) {
        self.state().settings.positioner = positioner;
        self.post(move |w| w.set_positioner(positioner));
    }
    fn id(&self) -> WindowId {
        self.identity.id
    }
    fn scale_factor(&self) -> f64 {
        self.state().facts.scale
    }
    fn request_redraw(&self) {
        self.redraws.ask(self.identity.id);
    }
    fn pre_present_notify(&self) {
        self.post(|w| w.pre_present_notify());
    }
    fn reset_dead_keys(&self) {
        self.post(|w| w.reset_dead_keys());
    }
    fn surface_position(&self) -> PhysicalPosition<i32> {
        self.state().facts.surface_position
    }
    fn outer_position(&self) -> Result<PhysicalPosition<i32>, RequestError> {
        self.state()
            .facts
            .outer_position
            .ok_or_else(|| NotSupportedError::new("the window has no position").into())
    }
    fn set_outer_position(&self, position: Position) {
        self.post(move |w| w.set_outer_position(position));
    }
    fn surface_size(&self) -> PhysicalSize<u32> {
        self.state().facts.surface_size
    }
    fn request_surface_size(&self, size: Size) -> Option<PhysicalSize<u32>> {
        self.post_resize(move |w| w.request_surface_size(size));
        None
    }
    fn outer_size(&self) -> PhysicalSize<u32> {
        self.state().facts.outer_size
    }
    fn safe_area(&self) -> PhysicalInsets<u32> {
        self.state().facts.safe_area
    }
    fn set_min_surface_size(&self, min_size: Option<Size>) {
        self.post(move |w| w.set_min_surface_size(min_size));
    }
    fn set_max_surface_size(&self, max_size: Option<Size>) {
        self.post(move |w| w.set_max_surface_size(max_size));
    }
    fn surface_resize_increments(&self) -> Option<PhysicalSize<u32>> {
        self.state().settings.increments
    }
    fn set_surface_resize_increments(&self, increments: Option<Size>) {
        {
            let mut state = self.state();
            let scale = state.facts.scale;
            state.settings.increments = increments.map(|s| s.to_physical(scale));
        }
        self.post(move |w| w.set_surface_resize_increments(increments));
    }
    fn set_title(&self, title: &str) {
        let title = title.to_owned();
        self.state().settings.title.clone_from(&title);
        self.post(move |w| w.set_title(&title));
    }
    fn set_transparent(&self, transparent: bool) {
        self.post(move |w| w.set_transparent(transparent));
    }
    fn set_blur(&self, blur: bool) {
        self.post(move |w| w.set_blur(blur));
    }
    fn set_visible(&self, visible: bool) {
        self.post(move |w| w.set_visible(visible));
    }
    fn is_visible(&self) -> Option<bool> {
        self.state().facts.visible
    }
    fn set_resizable(&self, resizable: bool) {
        self.state().settings.resizable = resizable;
        self.post(move |w| w.set_resizable(resizable));
    }
    fn is_resizable(&self) -> bool {
        self.state().settings.resizable
    }
    fn set_enabled_buttons(&self, buttons: WindowButtons) {
        self.state().settings.buttons = buttons;
        self.post(move |w| w.set_enabled_buttons(buttons));
    }
    fn enabled_buttons(&self) -> WindowButtons {
        self.state().settings.buttons
    }
    fn set_minimized(&self, minimized: bool) {
        self.post(move |w| w.set_minimized(minimized));
    }
    fn is_minimized(&self) -> Option<bool> {
        self.state().facts.minimized
    }
    fn set_maximized(&self, maximized: bool) {
        self.post(move |w| w.set_maximized(maximized));
    }
    fn is_maximized(&self) -> bool {
        self.state().facts.maximized
    }
    fn set_fullscreen(&self, fullscreen: Option<Fullscreen>) {
        self.post(move |w| match fullscreen {
            None => w.set_fullscreen(None),
            Some(f) => {
                if let Some(real) = real_fullscreen(f, w.available_monitors()) {
                    w.set_fullscreen(Some(real));
                }
            }
        });
    }
    fn fullscreen(&self) -> Option<Fullscreen> {
        self.state().facts.fullscreen.clone()
    }
    fn set_decorations(&self, decorations: bool) {
        self.state().settings.decorated = decorations;
        self.post(move |w| w.set_decorations(decorations));
    }
    fn is_decorated(&self) -> bool {
        self.state().settings.decorated
    }
    fn set_window_level(&self, level: WindowLevel) {
        self.post(move |w| w.set_window_level(level));
    }
    fn set_window_icon(&self, window_icon: Option<Icon>) {
        self.post(move |w| w.set_window_icon(window_icon));
    }
    /// The answer is the one winit's backends give, from what was asked
    /// before; a window whose backend has no IME at all still answers as if
    /// it had, for its real answer comes too late.
    fn request_ime_update(&self, request: ImeRequest) -> Result<(), ImeRequestError> {
        {
            let mut state = self.state();
            let ime = &mut state.settings.ime;
            match &request {
                ImeRequest::Enable(_) if ime.is_some() => {
                    return Err(ImeRequestError::AlreadyEnabled);
                }
                ImeRequest::Enable(enable) => *ime = Some(*enable.capabilities()),
                ImeRequest::Update(_) if ime.is_none() => {
                    return Err(ImeRequestError::NotEnabled);
                }
                ImeRequest::Disable => *ime = None,
                _ => {}
            }
        }
        self.post(move |w| {
            if let Err(e) = w.request_ime_update(request) {
                tracing::debug!("the window refused an IME request: {e}");
            }
        });
        Ok(())
    }
    fn ime_capabilities(&self) -> Option<ImeCapabilities> {
        self.state().settings.ime
    }
    fn focus_window(&self) {
        self.post(|w| w.focus_window());
    }
    fn has_focus(&self) -> bool {
        self.state().facts.focused
    }
    fn request_user_attention(&self, request_type: Option<UserAttentionType>) {
        self.post(move |w| w.request_user_attention(request_type));
    }
    fn set_theme(&self, theme: Option<Theme>) {
        self.post(move |w| w.set_theme(theme));
    }
    fn theme(&self) -> Option<Theme> {
        self.state().facts.theme
    }
    fn set_content_protected(&self, protected: bool) {
        self.post(move |w| w.set_content_protected(protected));
    }
    fn title(&self) -> String {
        self.state().settings.title.clone()
    }
    fn set_cursor(&self, cursor: Cursor) {
        self.post(move |w| w.set_cursor(cursor));
    }
    fn set_cursor_position(&self, position: Position) -> Result<(), RequestError> {
        self.request(move |w| w.set_cursor_position(position))
    }
    fn set_cursor_grab(&self, mode: CursorGrabMode) -> Result<(), RequestError> {
        self.request(move |w| w.set_cursor_grab(mode))
    }
    fn set_cursor_visible(&self, visible: bool) {
        self.post(move |w| w.set_cursor_visible(visible));
    }
    /// Posted, so the answer is `Ok`: a refusal is logged on the event
    /// thread.
    fn drag_window(&self) -> Result<(), RequestError> {
        self.post(|w| {
            if let Err(e) = super::platform::drag_window_late(w) {
                tracing::warn!("drag_window failed: {e}");
            }
        });
        Ok(())
    }
    /// As [`Self::drag_window`].
    fn drag_resize_window(&self, direction: ResizeDirection) -> Result<(), RequestError> {
        self.post(move |w| {
            if let Err(e) = w.drag_resize_window(direction) {
                tracing::warn!("drag_resize_window failed: {e}");
            }
        });
        Ok(())
    }
    fn show_window_menu(&self, position: Position) {
        self.post(move |w| w.show_window_menu(position));
    }
    fn set_cursor_hittest(&self, hittest: bool) -> Result<(), RequestError> {
        self.request(move |w| w.set_cursor_hittest(hittest))
    }
    fn current_monitor(&self) -> Option<MonitorHandle> {
        let id = self.state().facts.monitor?;
        self.monitors.by_id(id)
    }
    fn available_monitors(&self) -> Box<dyn Iterator<Item = MonitorHandle>> {
        Box::new(self.monitors.get().all.into_iter())
    }
    fn primary_monitor(&self) -> Option<MonitorHandle> {
        self.monitors.get().primary
    }
    fn rwh_06_display_handle(&self) -> &dyn rwh_06::HasDisplayHandle {
        self
    }
    fn rwh_06_window_handle(&self) -> &dyn rwh_06::HasWindowHandle {
        self
    }
}

impl rwh_06::HasDisplayHandle for HostWindow {
    fn display_handle(&self) -> Result<rwh_06::DisplayHandle<'_>, rwh_06::HandleError> {
        Err(rwh_06::HandleError::Unavailable)
    }
}

impl rwh_06::HasWindowHandle for HostWindow {
    fn window_handle(&self) -> Result<rwh_06::WindowHandle<'_>, rwh_06::HandleError> {
        Err(rwh_06::HandleError::Unavailable)
    }
}
