//! The [`App`] builder's rendering options: the renderer, the GPU device,
//! vsync, text rasterization, antialiasing and frame pacing.

use super::*;

impl<F, M> App<F, M>
where
    F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
{
    /// Raise the compositor GPU device's features and limits.
    ///
    /// rinch still owns the instance, picks a surface-compatible adapter and
    /// creates the device, so window presentation is always correct. Use this
    /// when an embedding renderer needs a higher-capability device so it can
    /// build its pipelines and textures on *rinch's* device and hand back a
    /// `TextureView` for zero-copy present. After startup, obtain the shared
    /// device via [`gpu_handle`](crate::shell::desktop::gpu_handle).
    ///
    /// Mutually exclusive with [`external_gpu`](App::external_gpu) — the last
    /// one set on *this* builder wins, because the builder holds one field and
    /// installs it once.
    ///
    /// It is installed into a process-wide `OnceLock` at [`run`](App::run),
    /// which ignores a second install, so a second `App` could not change it.
    /// That is unreachable rather than dangerous: a second `run` panics first,
    /// at `EventLoop::new`, because winit permits one event loop per process
    /// and answers `RecreationAttempt` after the first.
    #[cfg(feature = "gpu-renderer")]
    pub fn gpu_config(mut self, gpu: crate::shell::desktop::RinchGpuConfig) -> Self {
        self.gpu = Some(crate::shell::desktop::GpuInit::Config(Box::new(gpu)));
        self
    }

    /// Choose the renderer the window presents with.
    ///
    /// [`Renderer::Auto`](crate::Renderer::Auto), the default, presents on the
    /// GPU when the build has the GPU renderer (`gpu-renderer`, which `gpu`
    /// implies; `gpu` is one of rinch's default features) and the GPU starts,
    /// and falls back to the software renderer (with a warning in the log)
    /// when it does not. A software adapter (a CPU Vulkan driver such as lavapipe, or
    /// Windows' WARP) counts as a GPU that does not start: rinch's own
    /// software renderer is cheaper, so `Auto` takes it, and GPU frames and
    /// `gpu_handle` are then unavailable.
    /// [`Renderer::Software`](crate::Renderer::Software) never touches
    /// the GPU; [`Renderer::Gpu`](crate::Renderer::Gpu) panics rather than
    /// fall back. The `RINCH_RENDERER` environment variable (`auto`, `gpu`,
    /// `software` or `cpu`) overrides this, so a user can force a renderer
    /// without a rebuild.
    ///
    /// To leave the GPU renderer out of the build altogether, depend on rinch
    /// with `default-features = false, features = ["desktop"]` (or
    /// `["windowing"]`): the binary is smaller and the build shorter than the
    /// GPU build's (`hello-rinch-dom`, release, stripped: 31.4 MB against
    /// 39.3 MB, and about 276 s less release build time), and the app
    /// never opens a GPU device or holds its memory, which suits a small tool.
    /// Such a build has only the software renderer, whatever this asks for;
    /// `Renderer::Gpu` (or `RINCH_RENDERER=gpu`) there logs a warning that
    /// names the feature to enable.
    ///
    /// An app that configures the GPU device itself
    /// ([`gpu_config`](App::gpu_config), [`external_gpu`](App::external_gpu))
    /// always presents on the GPU, because its own pipelines need that device:
    /// it gets no fallback (a GPU that will not start panics), and a
    /// `Software` choice, from this method or from `RINCH_RENDERER`, is logged
    /// as a warning and ignored.
    #[cfg(feature = "windowing")]
    pub fn renderer(mut self, renderer: crate::shell::renderer::Renderer) -> Self {
        self.renderer = renderer;
        self
    }

    /// Start with vsync on (the default) or off (issue #2095). Off, the GPU
    /// renderer presents uncapped (`Immediate`, or `Mailbox` where the
    /// surface has no `Immediate`), so frames that follow each other — a
    /// continuous `RenderSurface`, an animation — are drawn as fast as they
    /// can be rather than once per display refresh. An idle window still
    /// sleeps.
    ///
    /// Change it while the app runs with
    /// [`rinch::window::set_vsync`](crate::window::set_vsync), which also
    /// says what the surface honoured; [`rinch::window::presentation`](crate::window::presentation)
    /// reads it. The software renderer has no present mode, and ignores it.
    #[cfg(feature = "windowing")]
    pub fn vsync(mut self, on: bool) -> Self {
        self.vsync = Some(on);
        self
    }

    /// Choose how text is rendered (issue #2286). Every field of the default
    /// [`TextRasterization`](crate::text_rasterization::TextRasterization) is `Auto`,
    /// which follows the OS's text settings
    /// ([`system_text_settings`](crate::text_rasterization::system_text_settings):
    /// fontconfig on Linux, `SystemParametersInfo` on Windows, grayscale and
    /// unhinted on macOS), as Chrome does.
    ///
    /// Light text is thickened a little by default ("stem darkening"), which
    /// makes light-on-dark text as heavy as the same text dark-on-light; turn
    /// it off with
    /// `.text_rasterization(TextRasterization::default().stem_darkening(StemDarkening::Off))`.
    /// Hinting follows the OS unless set. Both renderers apply both.
    #[cfg(any(feature = "windowing", feature = "android"))]
    pub fn text_rasterization(
        mut self,
        rasterization: crate::text_rasterization::TextRasterization,
    ) -> Self {
        self.text_rasterization = rasterization;
        self
    }

    /// Choose which GPU the GPU renderer uses on a machine with more than one
    /// (issue #3364). The default,
    /// [`GpuPreference::System`](crate::GpuPreference::System), is the GPU the
    /// desktop is drawn with, as a browser chooses: on a hybrid laptop the
    /// integrated one, so a rinch window does not wake the discrete GPU and
    /// keep it awake. [`LowPower`](crate::GpuPreference::LowPower) and
    /// [`HighPerformance`](crate::GpuPreference::HighPerformance) pick by kind
    /// of GPU instead. The `RINCH_GPU_PREFERENCE` environment variable
    /// (`system`, `low-power`, `high-performance`) overrides it.
    ///
    /// Unlike [`gpu_config`](App::gpu_config), this does not count as
    /// configuring the device: [`Renderer::Auto`](crate::Renderer::Auto) still
    /// falls back to software when the GPU cannot start, and
    /// `RINCH_RENDERER=software` is still honoured. It has no effect on a
    /// device the app supplies ([`external_gpu`](App::external_gpu)), whose
    /// adapter the app chose.
    #[cfg(feature = "gpu-renderer")]
    pub fn gpu_preference(mut self, preference: crate::GpuPreference) -> Self {
        self.gpu_preference = Some(preference);
        self
    }

    /// Choose the antialiasing the GPU renderer draws every window with
    /// (issue #2286): [`GpuAntialiasing::Area`](crate::GpuAntialiasing::Area),
    /// the default, or MSAA, for paths that overlap themselves (self-crossing
    /// strokes, overlapping contours), whose edges area coverage shades by the
    /// sum of the overlaps. The `RINCH_GPU_AA` environment variable
    /// (`area`, `msaa8`, `msaa16`) overrides it. The software renderer and
    /// Android ignore it.
    #[cfg(feature = "gpu-renderer")]
    pub fn gpu_antialiasing(mut self, mode: crate::GpuAntialiasing) -> Self {
        self.gpu_antialiasing = Some(mode);
        self
    }

    /// Choose whether the GPU renderer paces its presents on Wayland by frame
    /// callbacks (issue #2669), so that a window the compositor does not show
    /// (a layer surface under another, a toplevel on a hidden workspace)
    /// cannot stall the app. The default,
    /// [`WaylandFramePacing::Auto`](crate::WaylandFramePacing::Auto), paces
    /// only where the compositor does not offer `wp_fifo_v1` (with it, the
    /// driver paces `Fifo` itself and a hidden window cannot stall). The
    /// `RINCH_WAYLAND_FRAME_PACING` environment variable (`auto`, `on`,
    /// `off`) overrides it. The same as [`crate::set_wayland_frame_pacing`],
    /// which it calls.
    #[cfg(feature = "gpu-renderer")]
    pub fn wayland_frame_pacing(self, mode: crate::WaylandFramePacing) -> Self {
        crate::shell::frame_pacing::set_wayland_frame_pacing(mode);
        self
    }

    /// Composite and present each window's picture on a thread of its own
    /// (issue #3894). Off by default. A `GameViewport` or a
    /// [`RenderSurface`](crate::render_surface::RenderSurface) whose frames
    /// another thread gives
    /// ([`GpuTextureRegistrar::publish`](crate::render_surface::GpuTextureRegistrar::publish),
    /// [`SurfaceWriter::submit_frame`](crate::render_surface::SurfaceWriter::submit_frame))
    /// then keeps showing new ones while the interface thread is busy, or
    /// stuck; the interface over it stays as it was last painted.
    /// [`RenderSurfaceHandle::status`](crate::render_surface::RenderSurfaceHandle::status)
    /// says whether a surface is shown this way.
    ///
    /// It costs a copy of what each interface paint changed, three textures
    /// of the window's size, and up to a frame of latency for the interface.
    ///
    /// Presented as without it: the software renderer, layer-shell windows
    /// (on Wayland also most overlays) and the DevTools window. The first two
    /// are said once in the log. With it,
    /// [`on_frame_composited`](crate::window::on_frame_composited) hands over
    /// a copy, after the present;
    /// [`on_frame_composited_on_presenter`](crate::window::on_frame_composited_on_presenter)
    /// runs on that thread, before it.
    ///
    /// ```ignore
    /// App::new(app).presenter_thread(true).run();
    /// ```
    #[cfg(feature = "windowing")]
    pub fn presenter_thread(self, on: bool) -> Self {
        crate::shell::presenter_choice::set_presenter_threads(on);
        self
    }

    /// Measure how long the GPU draws the interface's paints, for
    /// [`paint_gpu_time`](crate::paint_gpu_time()) to answer (issue #3894). Off
    /// by default.
    ///
    /// It needs a GPU device with `TIMESTAMP_QUERY`: rinch's own is asked for
    /// it where the adapter has it, one of the app's
    /// ([`external_gpu`](Self::external_gpu)) is used as it is. It costs three
    /// small submissions a paint (five where the paint draws slices around a
    /// surface).
    #[cfg(feature = "gpu-renderer")]
    pub fn measure_paint_gpu_time(self, on: bool) -> Self {
        crate::paint_gpu_time::set_on(on);
        self
    }

    /// What to do when the user closes a window and the interface does not
    /// answer, for an app run with
    /// [`run_on_interface_thread`](crate::run_on_interface_thread) (without it,
    /// this does nothing).
    ///
    /// Such an app goes on answering the desktop while its interface is stuck,
    /// so the desktop does not offer to end it. Instead, a second request to
    /// close a window, 5 seconds or more after one the interface has not
    /// answered, calls `handler`. [`Unresponsive::Exit`](crate::Unresponsive::Exit)
    /// ends the process with status 1; what the interface has not saved is
    /// lost. [`Unresponsive::Wait`](crate::Unresponsive::Wait) goes on, and a
    /// request 5 seconds later asks again. Without a handler the answer is
    /// `Exit`.
    ///
    /// The handler runs on a thread of its own and may take as long as it
    /// likes (to save something, or ask the user in another process): windows,
    /// events and frames go on meanwhile, and it is never called twice at
    /// once. It cannot read signals or the document, which are the stuck
    /// interface's. A panic in it counts as `Exit`.
    ///
    /// `Exit` stops the threads that present, waits for them for 2 seconds at
    /// most, and ends the process without running destructors or `atexit`
    /// handlers. If the interface has answered by then, it goes on instead.
    /// The app is asked once at a time: while the handler runs, further close
    /// requests change nothing, so it must return in the end.
    ///
    /// A close request made while a file or message dialog blocks
    /// the interface is not counted.
    ///
    /// ```ignore
    /// App::new(app).on_unresponsive(|| {
    ///     save_emergency_copy();
    ///     rinch::Unresponsive::Exit
    /// })
    /// ```
    #[cfg(feature = "windowing")]
    pub fn on_unresponsive(
        mut self,
        handler: impl Fn() -> crate::Unresponsive + Send + 'static,
    ) -> Self {
        self.on_unresponsive = Some(Box::new(handler));
        self
    }

    /// Let the GPU renderer have at most `frames` frames in flight on the GPU
    /// (issue #2688): before a frame's GPU work starts, it waits until the
    /// frame `frames` frames back has finished. The default,
    /// [`DEFAULT_GPU_FRAMES_IN_FLIGHT`](crate::gpu_frames_in_flight::DEFAULT_GPU_FRAMES_IN_FLIGHT)
    /// (2), lets the CPU encode a frame while the GPU draws the last; `1`
    /// keeps the least memory; `0` sets no limit. Each frame in flight holds
    /// wgpu command encoders, and the driver keeps the memory of the most that
    /// were ever alive at once for the life of the process (on RADV 1.3 to
    /// 4 MiB each). The `RINCH_GPU_FRAMES_IN_FLIGHT` environment variable
    /// overrides it. The same as [`crate::set_gpu_frames_in_flight`], which
    /// it calls.
    #[cfg(feature = "gpu-renderer")]
    pub fn gpu_frames_in_flight(self, frames: usize) -> Self {
        crate::gpu_frames_in_flight::set_gpu_frames_in_flight(frames);
        self
    }

    /// Compile each GPU renderer's shaders on `threads` threads (issue
    /// #2468). The default is the machine's parallelism, at most
    /// [`DEFAULT_MAX_INIT_THREADS`](crate::gpu_init::DEFAULT_MAX_INIT_THREADS)
    /// (one on macOS). More threads make a start with a cold driver shader
    /// cache a little faster, and leave more of the compilers' freed memory
    /// in the process. The `RINCH_GPU_INIT_THREADS` environment variable
    /// overrides it. The same as [`crate::set_gpu_init_threads`], which it
    /// calls.
    #[cfg(feature = "gpu-renderer")]
    pub fn gpu_init_threads(self, threads: std::num::NonZeroUsize) -> Self {
        crate::gpu_init::set_gpu_init_threads(threads);
        self
    }

    /// Run on an embedder-provided GPU device.
    ///
    /// The embedder creates the whole GPU stack with its own `DeviceDescriptor`
    /// and hands it over; rinch creates only the window surface, validates that
    /// the adapter can present to it, and composites directly onto the provided
    /// device — no `request_device`, no CPU readback.
    ///
    /// Prefer [`gpu_config`](App::gpu_config) when you only need to raise
    /// features and limits: letting rinch own device creation guarantees
    /// surface compatibility.
    ///
    /// rinch does not watch this device for its loss: the app does, and says so
    /// with [`ExternalGpu::loss_reporter`](crate::shell::desktop::ExternalGpu::loss_reporter).
    ///
    /// # Panics
    ///
    /// [`run`](App::run) panics if the supplied adapter cannot present to
    /// rinch's window surface.
    #[cfg(feature = "gpu-renderer")]
    pub fn external_gpu(mut self, gpu: crate::shell::desktop::ExternalGpu) -> Self {
        self.gpu = Some(crate::shell::desktop::GpuInit::External(gpu));
        self
    }

    /// Draw CSS animations and transitions at most `hz` times a second, in
    /// every window of the app, each on its own (#3329). Off by default: an
    /// animation draws every frame its output changes, as in Chrome. A cap
    /// suits an app that sits open in the background (a dashboard, a system
    /// monitor) or a battery-saver mode, and costs smoothness: a spinner capped at 20 draws
    /// 20 frames a second whatever the display's rate. The end of an
    /// animation's run and of a transition is never held back. `hz` must be
    /// positive and finite; anything else leaves the cap off. Change it while
    /// the app runs with [`crate::set_max_animation_rate`], which explains the
    /// details. Not applied on the web, where the browser runs the
    /// animations.
    #[cfg(any(feature = "windowing", feature = "android"))]
    pub fn max_animation_rate(mut self, hz: f64) -> Self {
        self.animation.max_rate = Some(hz).filter(|hz| hz.is_finite() && *hz > 0.0);
        self
    }

    /// Keep CSS animations and transitions ticking in a window that cannot
    /// be seen: minimized, fully covered, on another workspace, or hidden by
    /// the app (#3328). Off by default: such a window ticks nothing and does
    /// not wake the event loop for its animations, and when it is shown they
    /// are where they would have been, as a browser tab's are. See
    /// [`crate::set_animate_while_hidden`], which changes it while the app
    /// runs.
    #[cfg(any(feature = "windowing", feature = "android"))]
    pub fn animate_while_hidden(mut self, on: bool) -> Self {
        self.animation.while_hidden = on;
        self
    }
}
