//! The main window's attributes, geometry, layer-shell state, creation, hiding and showing, and its renderer.

use super::*;

mod appearance;
mod gpu_start;
mod hidden_prepare;
mod layer_surface;

#[cfg(all(test, feature = "gpu-renderer"))]
pub(super) use gpu_start::OffscreenStart;
#[cfg(feature = "gpu-renderer")]
pub(super) use gpu_start::VELLO_CHECK_INTERVAL;

/// Ask again in a second whether an output has appeared for a layer surface
/// the compositor closed with none left (#1523).
pub(super) fn arm_layer_output_retry() {
    rinch_core::set_timeout(1000, || {
        send_native_event(RinchNativeEvent::RetryLayerOutput)
    });
}

/// What [`ShellWindow::store_layer_surface`] stored, and what it replaced.
pub(super) struct StoredLayer {
    /// The configuration before, as the window's spec had it.
    pub(super) was: rinch_core::element::LayerSurface,
    /// Whether the window was a layer surface on its backend before.
    pub(super) was_layer: bool,
    /// The configuration stored: the one given, with a live surface's
    /// namespace kept.
    pub(super) surface: rinch_core::element::LayerSurface,
}

/// A window's Wayland app id from its `props`: `WindowProps::app_id`, else
/// the one derived from the executable. `None` off Linux and the BSDs.
fn wayland_app_id_of(props: &rinch_core::element::WindowProps) -> Option<String> {
    #[cfg(freedesktop)]
    return Some(resolved_app_id(props.app_id.as_deref()));
    #[cfg(not(freedesktop))]
    {
        let _ = props;
        None
    }
}

impl ShellWindow {
    /// The attributes of the main window, for its first creation and for
    /// the re-creation [`Self::show_window`] makes, with the overlay steps
    /// (#1519) folded in. `first` installs the Wayland icon and reports an icon
    /// that does not decode; a re-creation does neither again.
    /// `first_appearance` is the window's first time on screen, which takes
    /// the requested position when no geometry was saved.
    pub(super) fn main_window_attributes(
        &self,
        steps: WindowSteps,
        backend: Backend,
        first: bool,
        first_appearance: bool,
    ) -> WindowAttributes {
        let mut window_attrs = WindowAttributes::default()
            .with_title(&self.title)
            .with_surface_size(winit::dpi::LogicalSize::new(self.width, self.height));

        // app_id on Wayland (always resolved) and WM_CLASS on X11 (only an
        // explicit app_id; winit's argv[0] default otherwise, as before).
        let app_id = self.wayland_app_id();
        #[cfg(freedesktop)]
        if let Some(id) = &app_id {
            *WINDOW_APP_ID.lock().unwrap_or_else(|p| p.into_inner()) = Some(id.clone());
        }
        let x11_class: Option<String> = self
            .app
            .window_props
            .as_ref()
            .and_then(|props| props.app_id.clone());
        if let Some(props) = &self.app.window_props {
            if props.borderless {
                window_attrs = window_attrs.with_decorations(false);
            }
            if props.transparent {
                window_attrs = window_attrs.with_transparent(true);
            }
            if !props.resizable {
                window_attrs = window_attrs.with_resizable(false);
            }
            // Every raised level is winit's `AlwaysOnTop`; macOS sets the
            // exact `StatusBar` / `ScreenSaver` level after creation (#1549).
            if props.effective_level() != rinch_core::element::WindowLevel::Normal {
                window_attrs =
                    window_attrs.with_window_level(winit::window::WindowLevel::AlwaysOnTop);
            }
            if let Some(icon_data) = props.icon {
                // Set window icon (works on X11 and Windows)
                match load_window_icon(icon_data) {
                    Ok(icon) => {
                        window_attrs = window_attrs.with_window_icon(Some(icon));
                    }
                    Err(e) if first => {
                        tracing::warn!("Failed to load window icon: {}", e);
                    }
                    Err(_) => {}
                }
                // On Wayland, write icon to a temp file and install a .desktop entry
                // so the compositor can find it via the app_id.
                #[cfg(freedesktop)]
                if first {
                    let app_id = resolved_app_id(props.app_id.as_deref());
                    install_wayland_icon(&app_id, icon_data);
                }
            }
        }
        // The geometry the window had when it was hidden (#1546), or the
        // requested `WindowProps::x`/`y` on its first appearance — a first
        // creation, or the first show after a hidden start (#1520).
        let requested = self.requested_position().map(|r| r.at);
        let requested_maximized = self.app.window_props.as_ref().is_some_and(|p| p.maximized);
        let window_attrs = self.saved_geometry.apply(
            window_attrs,
            requested,
            requested_maximized,
            first_appearance,
        );
        // The size limits (#3296), at the zoom now, and the size given or
        // saved kept inside them: a window shown again after its limits or
        // the zoom changed comes back at a size they allow.
        if first {
            self.warn_ignored_size_limits();
        }
        let limits = self.size_limits();
        let window_attrs = if self.resizable() {
            limits.apply_to_attributes(window_attrs)
        } else {
            limits.clamp_attributes_size(window_attrs)
        };
        // A Wayland layer surface: the app's own (#2413), or an overlay
        // (#1523) placed by its margins: the saved position, or the
        // requested one on a first appearance.
        let layer = steps
            .wayland_layer
            .then(|| self.layer_spec(first_appearance));
        // On Wayland the first buffer is painted at the scale the surface
        // will most likely get (#2652).
        let initial_scale =
            (backend == Backend::Wayland).then(|| self.initial_surface_scale(first_appearance));
        // The token the window is to be activated with (#2817), on Wayland:
        // not for a layer surface (nothing to activate) or a non-activating
        // window (which never takes focus).
        let non_activating = self
            .app
            .window_props
            .as_ref()
            .is_some_and(|p| p.non_activating);
        let activation_token = self
            .activation_token
            .as_deref()
            .filter(|_| backend == Backend::Wayland && !steps.wayland_layer && !non_activating);
        overlay_window::apply_to_attributes(
            window_attrs,
            steps,
            backend,
            app_id.as_deref(),
            x11_class.as_deref(),
            layer.as_ref(),
            initial_scale,
            activation_token,
        )
    }

    /// The overlay steps (#1519) for the main window on `backend`. The
    /// `first` creation starts click-through from
    /// `WindowProps::click_through`; a re-creation by `show_window` keeps the
    /// state the runtime toggle left.
    pub(super) fn main_window_steps(&mut self, backend: Backend, first: bool) -> WindowSteps {
        if first {
            self.click_through = self
                .app
                .window_props
                .as_ref()
                .is_some_and(|p| p.click_through);
            self.input_region = self
                .app
                .window_props
                .as_ref()
                .map_or(Default::default(), |p| p.input_region);
        }
        match &self.app.window_props {
            Some(props) => WindowSteps::plan(props, self.click_through, backend),
            None => WindowSteps::plan(&Default::default(), self.click_through, backend),
        }
    }

    /// Record a click-through toggle (`set_click_through_current_window`) so
    /// a window re-created by `show_window` comes back the same. Returns the
    /// state to apply to the live window.
    pub(super) fn note_click_through(&mut self, click_through: bool) -> bool {
        self.click_through = click_through;
        self.click_through
    }

    /// Publish what the system covers of `window`
    /// ([`safe_area_insets`](crate::window::safe_area_insets)), in the
    /// document's own pixels.
    pub(super) fn note_safe_area(&mut self, window: &dyn winit::window::Window) {
        let insets = window.safe_area();
        let scale = self.scale_factor();
        let css = |physical: u32| f64::from(physical) / scale;
        self.app.publish_window_state(crate::window::WindowFacts {
            safe_area: Some(
                crate::window::SafeAreaInsets {
                    top: css(insets.top),
                    right: css(insets.right),
                    bottom: css(insets.bottom),
                    left: css(insets.left),
                }
                .above_keyboard(self.app.keyboard_inset()),
            ),
            ..Default::default()
        });
    }

    /// Take what the on-screen keyboard covers of the window now
    /// ([`keyboard_inset`](crate::window::keyboard_inset)), in the document's
    /// own pixels: asked on every turn, as the keyboard, the window's size and
    /// the zoom each change it.
    #[cfg(target_os = "ios")]
    pub(super) fn note_keyboard(&mut self) {
        let Some(window) = self.window.as_ref().map(|w| w.window.clone()) else {
            return;
        };
        let points = crate::shell::event_host::platform::ios::keyboard_inset(&*window);
        let inset = points * window.scale_factor() / self.scale_factor();
        // One batch: the two are often added up.
        rinch_core::batch(|| {
            if self.app.set_keyboard_inset(inset) {
                self.note_safe_area(&*window);
            }
        });
    }

    /// Keep the saved normal geometry and the published one current
    /// (#1546). Only for a window that is on screen: a hidden start's sizing
    /// window sits wherever it was created.
    pub(super) fn note_geometry(&mut self, window: &dyn winit::window::Window) {
        if !self.shown_once {
            return;
        }
        self.take_reading(
            window_geometry::WindowReading::of(window),
            monitor_name(window),
        );
    }

    /// [`Self::note_geometry`] past the window: a reading of the live main
    /// window, through the wait for a maximize the platform has not reported
    /// yet.
    /// End the maximize wait with one reading of the live main window,
    /// believed: when its grace ends (a window the window manager never
    /// maximized, moved inside the grace and then left alone, has had no
    /// reading since) and at close (what `on_close_requested` reads).
    pub(super) fn settle_maximize_wait(&mut self) {
        if self.maximize_wait == window_geometry::MaximizeWait::Done {
            return;
        }
        let read = self.window.as_ref().filter(|_| self.shown_once).map(|w| {
            (
                window_geometry::WindowReading::of(w.raw()),
                monitor_name(w.raw()),
            )
        });
        self.settle_maximize_wait_with(read);
    }

    /// [`Self::settle_maximize_wait`] past the window.
    fn settle_maximize_wait_with(
        &mut self,
        read: Option<(window_geometry::WindowReading, Option<String>)>,
    ) {
        self.maximize_wait = window_geometry::MaximizeWait::Done;
        if let Some((reading, monitor)) = read {
            self.take_reading(reading, monitor);
        }
    }

    fn take_reading(&mut self, reading: window_geometry::WindowReading, monitor: Option<String>) {
        let reading = self
            .maximize_wait
            .filter(reading, std::time::Instant::now());
        self.saved_geometry.note(&reading);
        window_geometry::publish_window(self.facts_key, &reading, monitor);
        self.publish_layer_position();
    }
}

/// The scale of the output with id `id` among `outputs`, else the one named
/// `name`, else of the first one listed (#2633, [`ShellWindow::likely_scale`]);
/// `None` with none listed.
fn likely_output_scale(
    outputs: &[crate::outputs::Output],
    id: Option<crate::outputs::OutputId>,
    name: Option<&str>,
) -> Option<f64> {
    id.and_then(|id| outputs.iter().find(|o| o.id == id))
        .or_else(|| name.and_then(|n| outputs.iter().find(|o| o.name.as_deref() == Some(n))))
        .or(outputs.first())
        .map(|o| o.scale)
}

/// Whether the app's window starts hidden: `WindowProps::visible` is `false`
/// (issue #1520). Absent props mean a visible window.
fn starts_hidden(props: Option<&rinch_core::element::WindowProps>) -> bool {
    props.is_some_and(|p| !p.visible)
}

/// `attrs` made at a content-sized window's content size, when it has one
/// (#2552). The content's size is in CSS px; winit's logical size is the
/// display's, which the app's `zoom` makes larger (as `follow_content_size`
/// asks), so the first buffer is the content's size at the zoomed scale.
pub(super) fn with_content_size(
    attrs: WindowAttributes,
    size: Option<(u32, u32)>,
    zoom: f64,
) -> WindowAttributes {
    match size {
        Some((width, height)) => {
            attrs.with_surface_size(LogicalSize::new(width as f64 * zoom, height as f64 * zoom))
        }
        None => attrs,
    }
}

/// The first creation's attributes for a hidden start (#1520): `visible:
/// false` whatever the overlay steps (#1519) chose. That window only sizes the
/// root and is destroyed before anything is presented (X11 and Windows honour
/// `with_visible(false)`; Wayland maps no toplevel until a buffer is attached,
/// and none ever is). The overlay steps' own creation visibility is about the
/// window `show_window` makes later — on macOS a non-activating panel is
/// created *visible*, since a hidden-then-`set_visible` show would make it key —
/// and that re-creation takes the overlay attributes unchanged. A start that
/// is not hidden is left exactly as the overlay steps built it.
fn hidden_start_attributes(attrs: WindowAttributes, hidden: bool) -> WindowAttributes {
    if hidden {
        attrs.with_visible(false)
    } else {
        attrs
    }
}

/// Whether `can_create_surfaces` creates the main window: only when there is
/// none **and** nothing is mounted. A mounted document with no window was
/// hidden on purpose (started hidden, #1520, or sent to the tray), and
/// creating the window here would mount the root a second time.
pub(super) fn creates_window_on_surfaces(has_window: bool, mounted: bool) -> bool {
    !has_window && !mounted
}

#[cfg(test)]
mod hidden_start_tests;

/// A `WindowProps::x`/`y` the window can be reached at.
#[derive(Debug, Clone, PartialEq)]
struct RequestedPosition {
    /// As asked, logical pixels: what an app reads back.
    logical: (f64, f64),
    /// What winit is given.
    at: Position,
    /// The monitor it was read in the scale of, by name.
    monitor: Option<String>,
}

/// The platform's name for the monitor `window` is on (whose scale it has):
/// exactly what `MonitorHandle::name` answers, so a name published with a
/// position finds the same monitor in `connected_monitors`.
fn monitor_name(window: &dyn winit::window::Window) -> Option<String> {
    window
        .current_monitor()
        .and_then(|m| m.name().map(|n| n.into_owned()))
}

#[cfg(test)]
mod layer_drag_tests;

/// #1884: the runtime's half of bringing a window back — the requested
/// position filtered by reachability, a saved one dropped at a show, the
/// creation geometry published on a first appearance (a hidden start's
/// first show included), and readings taken through the maximize wait.
#[cfg(test)]
mod window_restore_tests;

/// #2464: what the native events of a turn ask of a layer surface is staged,
/// in the order asked, for the turn's one commit. The commit itself, in
/// either order of the calls, is pinned live by
/// `tests/it/layer_one_commit_2464.rs`.
#[cfg(test)]
mod layer_commit_2464_tests;

#[cfg(all(test, software_shell))]
#[path = "prepare_2633_tests.rs"]
mod prepare_2633_tests;

#[cfg(all(test, software_shell))]
#[path = "prepare_2633_pixels_tests.rs"]
mod prepare_2633_pixels_tests;

#[cfg(test)]
#[path = "initial_scale_2652_tests.rs"]
mod initial_scale_2652_tests;

#[cfg(test)]
#[path = "layer_namespace_2821_tests.rs"]
mod layer_namespace_2821_tests;
