//! Starting the main window's GPU renderer, or falling back to software.

use super::*;

impl ShellWindow {
    /// [`Self::prepare_hidden`]'s GPU half: `false` when the window will not
    /// present on the GPU (software chosen, a CPU adapter declined, the GPU
    /// would not start and the choice falls back, or its device kept getting
    /// lost), and the software renderer is prepared instead.
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn prepare_gpu(
        &mut self,
        choice: super::renderer::Renderer,
        scale: f64,
        size: (u32, u32),
    ) -> bool {
        use super::renderer::tries_gpu;
        let configured = super::desktop::gpu_init_installed();
        if super::device_loss::gpu_given_up() || !tries_gpu(choice, configured) {
            return false;
        }
        let physical = (
            (size.0 as f64 * scale).round() as u32,
            (size.1 as f64 * scale).round() as u32,
        );
        // One whose own device was lost since the last preparation draws no
        // more, and only this window knows of it: another is built.
        let parked = self.parked_renderer.take();
        let mut renderer = match parked.filter(|r| !r.lost_its_own_device()) {
            Some(renderer) => renderer,
            None => match self.start_offscreen_with(
                std::time::Instant::now(),
                choice,
                configured,
                |_| WgpuRenderer::try_new_offscreen(physical.0, physical.1, choice),
            ) {
                OffscreenStart::Built(renderer) => {
                    self.note_renderer_built(true);
                    renderer
                }
                OffscreenStart::Software => return false,
                OffscreenStart::Nothing | OffscreenStart::Waits => return true,
            },
        };
        renderer.size_detached(physical.0, physical.1);
        self.renderer = Some(renderer);
        let painted = self.paint_gpu_at(scale, size);
        self.parked_renderer = self.renderer.take();
        if let Err(e) = painted {
            tracing::warn!("rinch: preparing the hidden window failed: {e}");
        }
        true
    }

    /// The renderer [`Self::prepare_gpu`] builds for a hidden window with no
    /// renderer parked, made by `build`, and what the preparation does when
    /// the GPU will not start: within a device loss's recovery (#2824, as
    /// [`Self::start_renderer_with`] for a show), the window waits for the
    /// rebuild ([`Self::awaits_gpu`]), which builds its renderer on the new
    /// device and prepares it again; otherwise the startup rule decides: it
    /// prepares with software where the show would fall back to it, and
    /// prepares nothing where the show would panic (the show says so then).
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn start_offscreen_with<R>(
        &mut self,
        now: std::time::Instant,
        choice: super::renderer::Renderer,
        configured: bool,
        build: impl FnOnce(&mut Self) -> Result<R, super::desktop::GpuStartError>,
    ) -> OffscreenStart<R> {
        use super::desktop::GpuStartError;
        use super::renderer::{OnGpuFailure, on_gpu_failure};
        match build(self) {
            Ok(renderer) => OffscreenStart::Built(renderer),
            Err(GpuStartError::DeclinedCpuAdapter(_)) => OffscreenStart::Software,
            Err(e) if super::device_loss::gpu_recovering(now) => {
                tracing::info!(
                    "rinch: no GPU renderer yet after the device loss ({e}); the prepared window \
                     waits for the device"
                );
                self.awaits_gpu = true;
                OffscreenStart::Waits
            }
            Err(e) => {
                tracing::warn!("rinch: the GPU renderer could not be prepared ({e})");
                match on_gpu_failure(choice, configured) {
                    OnGpuFailure::FallBack => OffscreenStart::Software,
                    OnGpuFailure::Panic => OffscreenStart::Nothing,
                }
            }
        }
    }

    /// The GPU renderer for `window` ([`start_gpu_renderer`]): the one kept
    /// from the hidden window when there is one and it presents to `window`
    /// (#2545), else a new one; and whether a new one was built.
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn start_gpu_renderer(
        &mut self,
        window: &dyn winit::window::Window,
        transparent: bool,
    ) -> (Option<WgpuRenderer>, bool) {
        self.start_renderer_with(
            std::time::Instant::now(),
            |w| w.try_start_gpu_renderer(window, transparent),
            |w| {
                let parked = w.parked_renderer.take();
                start_gpu_renderer(window, transparent, parked)
            },
            (None, false),
        )
    }

    /// Start a renderer with `startup` (the startup rule), except within a
    /// device loss's recovery (#1788, [`super::device_loss::gpu_recovering`]):
    /// a window shown or made then (a tray app's window, DevTools) tries with
    /// `try_start`, and one whose GPU will not start yet answers `waiting`
    /// and waits for the rebuild ([`Self::awaits_gpu`]) instead of panicking
    /// or falling back to software for good. It tries at once, also while the
    /// rebuild waits after a quick loss: someone asked for the window now, and
    /// a loss of the device it makes counts like any other.
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn start_renderer_with<R>(
        &mut self,
        now: std::time::Instant,
        try_start: impl FnOnce(&mut Self) -> Result<R, String>,
        startup: impl FnOnce(&mut Self) -> R,
        waiting: R,
    ) -> R {
        if !super::device_loss::gpu_recovering(now) {
            return startup(self);
        }
        match try_start(self) {
            Ok(started) => started,
            Err(e) => {
                tracing::info!(
                    "rinch: no GPU renderer yet after the device loss ({e}); the window waits \
                     for the device"
                );
                self.awaits_gpu = true;
                waiting
            }
        }
    }

    /// [`Self::start_gpu_renderer`] that answers a GPU that would not start
    /// with its error instead of the startup rule (a fallback to software,
    /// or a panic): for the rebuild after a device loss (#1788), which tries
    /// again while a driver reset settles.
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn try_start_gpu_renderer(
        &mut self,
        window: &dyn winit::window::Window,
        transparent: bool,
    ) -> Result<(Option<WgpuRenderer>, bool), String> {
        let parked = self.parked_renderer.take();
        try_start_gpu_renderer(window, transparent, parked).map_err(|(e, _)| e)
    }

    /// Count a renderer [`Self::start_gpu_renderer`] built in
    /// `gpu_renderers_built` (a no-op before the document is mounted).
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn note_renderer_built(&self, built: bool) {
        if built {
            self.app
                .perf_add(rinch_dom::perf::Counter::GpuRenderersBuilt, 1);
        }
    }

    /// Take the main window's new renderer (`None`: it presents with
    /// software), note what it does with vsync on and off, and publish what
    /// it does now (#2095): the GPU renderer's surface says; the software
    /// renderer has no present mode to switch.
    #[cfg(feature = "gpu-renderer")]
    pub(in crate::shell::rinch_runtime) fn renderer_started(
        &mut self,
        mut renderer: Option<WgpuRenderer>,
    ) {
        if let Some(r) = renderer.as_mut() {
            // The main window hands its frames to `on_frame_composited`
            // (#2215); the DevTools window's renderer is made elsewhere, and
            // a second window's keeps its own.
            r.presenter.hands_over_frames = !self.app.own_window_facts;
        }
        self.renderer = renderer;
        self.note_renderer_pacing();
    }

    /// [`Self::renderer_started`]'s second half; a build without `gpu-renderer` has
    /// only the software renderer, and calls it alone.
    pub(super) fn note_renderer_pacing(&mut self) {
        #[cfg(feature = "gpu-renderer")]
        let outcomes = self
            .renderer
            .as_ref()
            .map_or(crate::window::PacingOutcomes::UNSUPPORTED, |r| {
                r.pacing_outcomes()
            });
        #[cfg(not(feature = "gpu-renderer"))]
        let outcomes = crate::window::PacingOutcomes::UNSUPPORTED;
        self.pacing = Some(outcomes);
        // `rinch::window::vsync` describes the main window's surface.
        if !self.app.own_window_facts {
            crate::window::publish_pacing(self.pacing);
        }
    }
}

// ── Renderer choice ──────────────────────────────────────────────────────────

/// What a hidden window's preparation does for a GPU renderer it has none of
/// ([`ShellWindow::start_offscreen_with`]).
#[cfg(feature = "gpu-renderer")]
#[derive(Debug, PartialEq)]
pub(in crate::shell::rinch_runtime) enum OffscreenStart<R> {
    /// The renderer, built: the frame is prepared with it.
    Built(R),
    /// Prepare with the software renderer.
    Software,
    /// Prepare nothing: the show would panic, and says so then.
    Nothing,
    /// Prepare nothing yet: within a device loss's recovery the window waits
    /// for the rebuild, which prepares it on the new device (#2824).
    Waits,
}

/// How soon the loop looks again for Vello's counters of a frame the GPU has
/// not finished (#2071): half a 60 Hz frame. A window that overflowed is drawn
/// again this much after the GPU finishes, at the worst.
#[cfg(feature = "gpu-renderer")]
pub(in crate::shell::rinch_runtime) const VELLO_CHECK_INTERVAL: std::time::Duration =
    std::time::Duration::from_millis(8);

/// The GPU renderer for `window`, or `None` to present with software: when
/// software was chosen (and the app did not configure the GPU device itself,
/// see `renderer::tries_gpu`), or when the GPU would not start under
/// [`Renderer::Auto`](super::renderer::Renderer::Auto), a software adapter
/// included (`renderer::adapter_use`, #2436), or after its device kept getting
/// lost (`device_loss::gpu_given_up`). Also records which one
/// presents (`renderer::gpu_presenting`) and logs it. `parked`, the renderer
/// a hidden window had, presents to `window` when it can (#2545), and a new
/// one is built only when it cannot; the `bool` says whether one was built.
///
/// # Panics
///
/// When the GPU would not start and the choice does not allow a fallback
/// (`Renderer::Gpu`, or a device the app configured itself).
#[cfg(feature = "gpu-renderer")]
fn start_gpu_renderer(
    window: &dyn winit::window::Window,
    transparent: bool,
    parked: Option<WgpuRenderer>,
) -> (Option<WgpuRenderer>, bool) {
    use super::renderer::{OnGpuFailure, on_gpu_failure, set_gpu_presenting};
    match try_start_gpu_renderer(window, transparent, parked) {
        Ok(started) => started,
        Err((e, choice)) => match on_gpu_failure(choice, super::desktop::gpu_init_installed()) {
            OnGpuFailure::FallBack => {
                set_gpu_presenting(false);
                tracing::warn!(
                    "rinch: the GPU renderer could not start ({e}); presenting with the \
                     software renderer"
                );
                (None, false)
            }
            OnGpuFailure::Panic => panic!("{e}"),
        },
    }
}

/// [`start_gpu_renderer`] up to the startup rule: a GPU that would not start
/// is the error, with the renderer choice the rule is applied to.
#[cfg(feature = "gpu-renderer")]
fn try_start_gpu_renderer(
    window: &dyn winit::window::Window,
    transparent: bool,
    parked: Option<WgpuRenderer>,
) -> Result<(Option<WgpuRenderer>, bool), (String, super::renderer::Renderer)> {
    use super::desktop::GpuStartError;
    use super::renderer::{resolved, set_gpu_presenting, tries_gpu};

    if super::device_loss::gpu_given_up() {
        set_gpu_presenting(false);
        return Ok((None, false));
    }
    let choice = resolved();
    if !tries_gpu(choice, super::desktop::gpu_init_installed()) {
        set_gpu_presenting(false);
        tracing::info!("rinch: presenting with the software renderer (chosen)");
        return Ok((None, false));
    }
    let size = window.surface_size();
    // A window shown again presents with the renderer its hidden window had
    // (#2545), on a surface made for this one.
    if let Some(mut gpu) = parked {
        match gpu.attach_window(window, size.width, size.height, transparent) {
            Ok(()) => {
                set_gpu_presenting(true);
                return Ok((Some(gpu), false));
            }
            Err(e) => tracing::warn!(
                "rinch: the GPU renderer kept from the hidden window cannot present to the \
                 new one ({e}); building a new renderer"
            ),
        }
    }
    let gpu = match WgpuRenderer::try_new_for(
        window,
        size.width.max(1),
        size.height.max(1),
        transparent,
        choice,
    ) {
        Ok(gpu) => {
            set_gpu_presenting(true);
            Some(gpu)
        }
        Err(GpuStartError::DeclinedCpuAdapter(adapter)) => {
            set_gpu_presenting(false);
            tracing::warn!("{}", super::renderer::declined_adapter_warning(&adapter));
            None
        }
        Err(e) => return Err((e.to_string(), choice)),
    };
    let built = gpu.is_some();
    Ok((gpu, built))
}
