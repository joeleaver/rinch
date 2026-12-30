//! The GPU render callback in the browser (#1768, the `web-gpu` feature).
//!
//! [`RenderSurfaceHandle::set_gpu_render_callback`] draws a surface with the
//! GPU on the desktop and on the web alike. On the web rinch requests **one
//! WebGPU device** for the page, the first time a mounted surface with a GPU
//! render callback has a size, and hands each of that surface's frames the
//! canvas's current texture at the canvas's device-pixel size. The browser
//! composites the canvas with the page.
//!
//! - **The device.** By default rinch requests it with `Features::default()` /
//!   `Limits::default()`; [`set_gpu_config`] raises that, with the same
//!   [`RinchGpuConfig`] the desktop's `App::gpu_config` takes. An app that
//!   must make the device itself hands it over with [`set_external_gpu`],
//!   the desktop's [`ExternalGpu`].
//! - **Which GPU.** rinch states no power preference and lets the browser
//!   choose (#3364), as a page that says nothing does;
//!   [`set_gpu_preference`] asks for the low-power or the discrete GPU.
//! - **WebGPU only.** No WebGL: where the browser has no WebGPU adapter the
//!   surface reports no GPU frames
//!   ([`gpu_frames_available`](RenderSurfaceHandle::gpu_frames_available) stays
//!   `false`) and its ordinary [render callback](RenderSurfaceHandle::set_render_callback)
//!   runs instead, if it has one — set both to have a fallback that draws
//!   with [`SurfaceWriter::submit_frame`](crate::render_surface::SurfaceWriter::submit_frame).
//!   rinch asks for an adapter before it touches a canvas, so a canvas that
//!   falls back is never claimed by a WebGPU context.
//! - **Waiting for the device.** Acquiring it is asynchronous. Until it is
//!   ready, a surface with a GPU render callback draws nothing (neither
//!   callback runs, so a fallback frame does not claim the canvas for a 2D
//!   context first); then `gpu_frames_available` turns `true` and every such
//!   surface draws a frame.
//! - **Device loss.** A device rinch made and lost for a reason other than
//!   `destroy()` is **requested again**: the surfaces wait, as at the start,
//!   and draw with the new device, whose frames carry a new
//!   [`generation`](crate::render_surface::GpuSurfaceFrame::generation) —
//!   rebuild every pipeline, buffer and texture made on the old one when it
//!   changes. One that keeps getting lost within 10 s of its first use is
//!   requested again after growing waits, and no more at the fifth such loss
//!   in a row, as on the desktop. Then, or if no new device can be had (the
//!   browser blocks WebGPU after repeated GPU-process crashes), or the device
//!   was destroyed, the surfaces
//!   report no GPU frames from then on and the render callback runs. rinch
//!   does not watch an app-supplied device: an app that loses its own hands
//!   rinch the new one with [`set_external_gpu`] again.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use web_time::Instant;
use wgpu::{Backend, Backends, Features, Limits};

use crate::device_recovery::QuickLosses;
pub use crate::gpu_device::{ExternalGpu, RinchGpuConfig};
use crate::gpu_device::{device_features, device_limits};
pub use crate::gpu_preference::GpuPreference;
use crate::render_surface::{GpuSurfaceFrame, RenderSurfaceHandle};

mod device_loss;
pub(crate) use device_loss::surfaces_gone;
use device_loss::{WaitTimer, watch_for_loss};

/// [`set_gpu_config`] or [`set_gpu_preference`] was called after rinch had
/// begun requesting its device, so it would not apply to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebGpuAlreadyStarted;

impl std::fmt::Display for WebGpuAlreadyStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "rinch has already requested its WebGPU device; call set_gpu_config and \
             set_gpu_preference before the first surface with a GPU render callback mounts",
        )
    }
}

impl std::error::Error for WebGpuAlreadyStarted {}

/// Raise the requirements of the WebGPU device rinch requests for the page's
/// GPU render callbacks: the web's `App::gpu_config`.
///
/// Call it before the first surface with a GPU render callback mounts (in
/// `main`, before `rinch_web::mount`, say); after that rinch has begun
/// requesting its device with what it had, and this returns
/// [`WebGpuAlreadyStarted`]. A required feature or limit the adapter lacks
/// fails the device: the surfaces then report no GPU frames, and the error is
/// logged naming what was missing. Once an app device was handed over with
/// [`set_external_gpu`], rinch requests none, and this returns
/// [`WebGpuAlreadyStarted`] too.
pub fn set_gpu_config(config: RinchGpuConfig) -> Result<(), WebGpuAlreadyStarted> {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !matches!(s.phase, Phase::Idle) {
            return Err(WebGpuAlreadyStarted);
        }
        s.config = Some(Box::new(config));
        Ok(())
    })
}

/// Which GPU to ask the browser for (#3364): the web's
/// `App::gpu_preference`. By default ([`GpuPreference::System`]) rinch states
/// no preference and the browser chooses, which on a dual-GPU machine is
/// usually the low-power GPU; `HighPerformance` asks for the discrete one.
/// The browser may ignore the hint.
///
/// Like [`set_gpu_config`], call it before the first surface with a GPU
/// render callback mounts; after that, or once an app device was handed over,
/// it returns [`WebGpuAlreadyStarted`]. A device rinch requests again after a
/// loss uses it too.
pub fn set_gpu_preference(preference: GpuPreference) -> Result<(), WebGpuAlreadyStarted> {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !matches!(s.phase, Phase::Idle) {
            return Err(WebGpuAlreadyStarted);
        }
        s.preference = preference;
        Ok(())
    })
}

/// Draw the page's GPU render callbacks with the app's own WebGPU device: the
/// web's `App::external_gpu`.
///
/// rinch makes each surface's canvas surface from `gpu.instance` and draws on
/// `gpu.device`; it never requests a device of its own after this. Callable at
/// any time: a later call replaces the device (after the app's device was lost,
/// say), and every surface with a GPU render callback draws a frame on the new
/// one, with a new [`generation`](GpuSurfaceFrame::generation). An adapter that
/// is not a WebGPU one (`Backend::BrowserWebGpu`) is refused with an error in
/// the log, and the surfaces report no GPU frames.
pub fn set_external_gpu(gpu: ExternalGpu) {
    let backend = gpu.adapter.get_info().backend;
    let phase = if backend == Backend::BrowserWebGpu {
        Phase::Ready(Box::new(gpu))
    } else {
        tracing::error!(
            "rinch::web_gpu::set_external_gpu: the adapter is a {backend:?} one; GPU render \
             callbacks on the web draw with WebGPU only"
        );
        Phase::Unavailable
    };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.external = true;
        s.settle(phase);
    });
    wake_gpu_surfaces();
}

/// Whether the page's WebGPU device is ready to draw GPU frames with.
pub(crate) fn device_ready() -> bool {
    STATE.with(|s| matches!(s.borrow().phase, Phase::Ready(_)))
}

/// Where the page's device is, for a surface about to draw.
pub(crate) enum DeviceFor {
    /// Ready: the stack and its generation.
    Ready(Box<ExternalGpu>, u64),
    /// Being requested, or about to be; the surfaces are woken when it settles.
    Pending,
    /// None to be had: the surface draws with its CPU render callback.
    Unavailable,
}

/// The device a surface draws its GPU frame with. The first ask starts the
/// request for rinch's own device.
pub(crate) fn device_for_frame() -> DeviceFor {
    let start = STATE.with(|s| {
        let mut s = s.borrow_mut();
        match &s.phase {
            Phase::Ready(gpu) => return Err(DeviceFor::Ready(gpu.clone(), s.generation)),
            Phase::Pending => return Err(DeviceFor::Pending),
            Phase::Unavailable => return Err(DeviceFor::Unavailable),
            Phase::Waiting(until) => {
                let left = until.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    if s.timer.is_none() {
                        s.timer = WaitTimer::set(left);
                    }
                    if s.timer.is_some() {
                        return Err(DeviceFor::Pending);
                    }
                }
            }
            Phase::Idle => {}
        }
        s.timer = None;
        s.phase = Phase::Pending;
        Ok(())
    });
    match start {
        Ok(()) => {
            request_device();
            DeviceFor::Pending
        }
        Err(now) => now,
    }
}

// ── The page's device ────────────────────────────────────────────────────────

enum Phase {
    /// Nothing asked for a device yet.
    Idle,
    /// rinch is requesting its device.
    Pending,
    /// The device was lost again soon after it was made: the next one is
    /// requested then, if a surface still asks for it.
    Waiting(Instant),
    /// The device every GPU frame is drawn with.
    Ready(Box<ExternalGpu>),
    /// No device: GPU frames are not available.
    Unavailable,
}

struct State {
    phase: Phase,
    /// What [`set_gpu_config`] asked for.
    config: Option<Box<RinchGpuConfig>>,
    /// What [`set_gpu_preference`] asked for.
    preference: GpuPreference,
    /// The app handed its own device over: rinch requests none.
    external: bool,
    /// The current device's generation: 1 for the first, one more for each
    /// device after it. Frames carry it.
    generation: u64,
    /// The losses in a row of the devices rinch made.
    losses: QuickLosses,
    /// Set while a surface waits in [`Phase::Waiting`].
    timer: Option<WaitTimer>,
}

impl State {
    /// Enter `phase` after a request or a hand-over; a new device is a new
    /// generation.
    fn settle(&mut self, phase: Phase) {
        if matches!(phase, Phase::Ready(_)) {
            self.generation += 1;
        }
        self.timer = None;
        self.phase = phase;
    }
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State {
            phase: Phase::Idle,
            config: None,
            preference: GpuPreference::System,
            external: false,
            generation: 0,
            losses: QuickLosses::new(),
            timer: None,
        })
    };
}

/// Request rinch's own device, with what [`set_gpu_config`] asked for, in a
/// task, then settle and wake the surfaces.
fn request_device() {
    let config = STATE.with(|s| s.borrow().config.clone());
    wasm_bindgen_futures::spawn_local(async move {
        let acquired = acquire(config.as_deref()).await;
        let device = acquired.as_ref().ok().map(|gpu| gpu.device.clone());
        let phase = match acquired {
            Ok(gpu) => Phase::Ready(Box::new(gpu)),
            Err(why) => {
                tracing::warn!(
                    "no WebGPU device for RenderSurface GPU frames: {why}; surfaces draw with \
                     their render callback instead"
                );
                Phase::Unavailable
            }
        };
        let generation = STATE.with(|s| {
            let mut s = s.borrow_mut();
            // The app's own device arrived meanwhile: it stands.
            if s.external {
                return None;
            }
            s.settle(phase);
            Some(s.generation)
        });
        let Some(generation) = generation else {
            return;
        };
        if let Some(device) = device {
            watch_for_loss(&device, generation);
        }
        wake_gpu_surfaces();
    });
}

/// Request an adapter (WebGPU only, no surface: a canvas is not claimed by a
/// WebGPU context before there is a device to draw it with) and a device on it
/// with the app's config, or the defaults.
async fn acquire(config: Option<&RinchGpuConfig>) -> Result<ExternalGpu, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: Backends::BROWSER_WEBGPU,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: STATE.with(|s| s.borrow().preference).power_preference(),
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })
        .await
        .map_err(|e| format!("no WebGPU adapter ({e})"))?;
    if adapter.get_info().backend != Backend::BrowserWebGpu {
        return Err(format!(
            "the adapter is a {:?} one, not WebGPU",
            adapter.get_info().backend
        ));
    }
    let (required, optional, limits) = match config {
        Some(cfg) => (
            cfg.required_features,
            cfg.optional_features,
            device_limits(
                &cfg.required_limits,
                cfg.optional_limits.as_ref(),
                &adapter.limits(),
            ),
        ),
        None => (Features::default(), Features::empty(), Limits::default()),
    };
    // The canvas format is the browser's preferred one, `Bgra8Unorm` on most
    // desktops: its storage use needs `BGRA8UNORM_STORAGE`, asked for where the
    // adapter has it, as on the desktop.
    let features =
        device_features(required, optional, adapter.features(), true).map_err(|missing| {
            format!(
                "the adapter lacks the features rinch::web_gpu::set_gpu_config requires: \
                 {missing:?} (request them in `optional_features` to go without them where \
                 they are missing)"
            )
        })?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("rinch web device"),
            required_features: features,
            required_limits: limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::default(),
            experimental_features: wgpu::ExperimentalFeatures::default(),
        })
        .await
        .map_err(|e| {
            format!(
                "the device could not be created (the adapter may not support the \
                 features/limits requested via set_gpu_config): {e}"
            )
        })?;
    // The stack is the desktop's `ExternalGpu`, whose fields are `Arc`s; on
    // the web wgpu's types are neither `Send` nor `Sync`, and the `Arc` is
    // only the shared type's shape.
    #[allow(clippy::arc_with_non_send_sync)]
    Ok(ExternalGpu {
        instance,
        adapter: Arc::new(adapter),
        device: Arc::new(device),
        queue: Arc::new(queue),
    })
}

/// Every surface with a GPU render callback draws a frame: the device
/// settled, or changed.
fn wake_gpu_surfaces() {
    crate::render_surface::wake_gpu_surfaces();
    if let Some(f) = ON_SETTLED.with(Cell::get) {
        f();
    }
}

thread_local! {
    /// Called with the surfaces' wake: a surface worker's instance, which has
    /// no surface. Set by it, so that a build without one links nothing of it.
    static ON_SETTLED: Cell<Option<fn()>> = const { Cell::new(None) };
    /// Its say on whether a lost device is wanted again now. Unset on a page,
    /// which asks its surfaces.
    static WANTED: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
}

#[cfg(surface_worker)]
pub(crate) fn set_worker_hooks(on_settled: fn(), wanted: fn() -> bool) {
    ON_SETTLED.with(|slot| slot.set(Some(on_settled)));
    WANTED.with(|slot| slot.set(Some(wanted)));
}

/// Whether a lost device is replaced at once, without waiting to be asked for.
fn wanted_at_once() -> bool {
    WANTED
        .with(Cell::get)
        .map_or_else(crate::render_surface::has_gpu_surfaces, |wanted| wanted())
}

/// Whether there is no device to be had. Unlike [`device_for_frame`], asks for
/// none.
#[cfg(surface_worker)]
pub(crate) fn device_unavailable() -> bool {
    STATE.with(|s| matches!(s.borrow().phase, Phase::Unavailable))
}

// ── A surface's canvas ───────────────────────────────────────────────────────

/// A surface's canvas as a wgpu surface, configured for one device.
pub(crate) enum CanvasGpu {
    /// Configured on the device of `generation`.
    Ready {
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
        generation: u64,
    },
    /// The canvas would not take a WebGPU context (an app claimed another
    /// first): nothing is drawn on it until it is mounted again.
    Refused,
}

/// A canvas a GPU frame is drawn into.
#[derive(Clone)]
pub(crate) enum FrameCanvas {
    /// One in the page.
    Page(web_sys::HtmlCanvasElement),
    /// One the page handed to a worker.
    #[cfg(surface_worker)]
    Offscreen(web_sys::OffscreenCanvas),
}

impl FrameCanvas {
    fn size(&self) -> (u32, u32) {
        match self {
            Self::Page(c) => (c.width(), c.height()),
            #[cfg(surface_worker)]
            Self::Offscreen(c) => (c.width(), c.height()),
        }
    }

    fn target(self) -> wgpu::SurfaceTarget<'static> {
        match self {
            Self::Page(c) => wgpu::SurfaceTarget::Canvas(c),
            #[cfg(surface_worker)]
            Self::Offscreen(c) => wgpu::SurfaceTarget::OffscreenCanvas(c),
        }
    }
}

/// Whether a surface's next frame must be drawn whatever its pacing: its
/// canvas is not configured at `target`, or for the current device.
pub(crate) fn target_changed(
    surface: &RenderSurfaceHandle,
    target: (u32, u32),
    generation: u64,
) -> bool {
    match &*surface.web_gpu_canvas.borrow() {
        Some(CanvasGpu::Ready {
            config,
            generation: g,
            ..
        }) => (config.width, config.height) != target || *g != generation,
        Some(CanvasGpu::Refused) => false,
        None => true,
    }
}

/// The texture usages of a frame's target: those of the desktop's target, so
/// the same app code can copy out of it, sample it or copy into it.
const CANVAS_USAGES: wgpu::TextureUsages = wgpu::TextureUsages::RENDER_ATTACHMENT
    .union(wgpu::TextureUsages::TEXTURE_BINDING)
    .union(wgpu::TextureUsages::COPY_SRC)
    .union(wgpu::TextureUsages::COPY_DST);

/// Draw one GPU frame of `surface` on `gpu`'s device into its canvas's current
/// texture at `target` (the canvas's size, scaled to the device's limit).
pub(crate) fn draw_frame(
    surface: &RenderSurfaceHandle,
    gpu: &ExternalGpu,
    generation: u64,
    target: (u32, u32),
) {
    let Some(canvas) = surface.canvas.borrow().clone() else {
        return; // not mounted: the canvas's init asks for a frame
    };
    draw_on_canvas(
        &FrameCanvas::Page(canvas),
        &surface.web_gpu_canvas,
        gpu,
        generation,
        target,
        &mut |frame| {
            if let Some(callback) = surface.gpu_render_callback.borrow_mut().as_mut() {
                callback(frame);
            }
        },
    );
}

/// Have `draw` draw one frame into `canvas`'s current texture, whose wgpu
/// surface is kept in `state`.
pub(crate) fn draw_on_canvas(
    canvas: &FrameCanvas,
    state: &RefCell<Option<CanvasGpu>>,
    gpu: &ExternalGpu,
    generation: u64,
    target: (u32, u32),
    draw: &mut dyn FnMut(&GpuSurfaceFrame<'_>),
) {
    let mut state = state.borrow_mut();
    let stale = !matches!(&*state, Some(CanvasGpu::Ready { generation: g, .. }) if *g == generation)
        && !matches!(&*state, Some(CanvasGpu::Refused));
    if stale {
        *state = Some(configure_canvas(canvas.clone(), gpu, generation, target));
    }
    let Some(CanvasGpu::Ready {
        surface: canvas_surface,
        config,
        ..
    }) = state.as_mut()
    else {
        return;
    };
    // The canvas's backing store is the texture's size: wgpu sizes it when it
    // configures, and rinch's ResizeObserver sizes it to the layout, which
    // passes the target when the device's limit scales it down.
    let canvas_size = canvas.size();
    if (config.width, config.height) != target || canvas_size != target {
        config.width = target.0;
        config.height = target.1;
        crate::gpu_submit::configure_canvas(canvas_surface, &gpu.device, config);
    }
    let frame = match acquire_texture(canvas_surface, &gpu.device, config) {
        Some(frame) => frame,
        None => return,
    };
    let format = config.format;
    // The view and the texture are handles: no borrow of the canvas state is
    // held while the callback runs.
    drop(state);
    let view = frame
        .texture
        .create_view(&wgpu::TextureViewDescriptor::default());
    let frame_info = GpuSurfaceFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        texture: &frame.texture,
        target: &view,
        format,
        size: target,
        generation,
    };
    draw(&frame_info);
    gpu.queue.present(frame);
}

/// The canvas's current texture, configuring the canvas again once when it
/// says it is out of date or lost.
fn acquire_texture(
    surface: &wgpu::Surface<'static>,
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) -> Option<wgpu::SurfaceTexture> {
    use wgpu::CurrentSurfaceTexture as Current;
    for _ in 0..2 {
        match surface.get_current_texture() {
            Current::Success(t) | Current::Suboptimal(t) => return Some(t),
            Current::Outdated | Current::Lost => {
                crate::gpu_submit::configure_canvas(surface, device, config)
            }
            _ => return None,
        }
    }
    None
}

/// Make `canvas`'s wgpu surface for `gpu` and configure it at `target`: the
/// browser's preferred canvas format (the first the surface offers), with its
/// `…Srgb` view allowed as on the desktop, premultiplied alpha (the desktop
/// draws a frame as premultiplied too), and the desktop target's usages.
fn configure_canvas(
    canvas: FrameCanvas,
    gpu: &ExternalGpu,
    generation: u64,
    target: (u32, u32),
) -> CanvasGpu {
    let surface = match gpu.instance.create_surface(canvas.target()) {
        Ok(surface) => surface,
        Err(e) => {
            warn_refused_once(&e.to_string());
            return CanvasGpu::Refused;
        }
    };
    let caps = surface.get_capabilities(&gpu.adapter);
    let Some(&format) = caps.formats.first() else {
        warn_refused_once("the canvas offers no texture format");
        return CanvasGpu::Refused;
    };
    let srgb = format.add_srgb_suffix();
    let config = wgpu::SurfaceConfiguration {
        usage: CANVAS_USAGES,
        format,
        color_space: wgpu::SurfaceColorSpace::Auto,
        width: target.0,
        height: target.1,
        present_mode: wgpu::PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
        view_formats: if srgb == format { vec![] } else { vec![srgb] },
    };
    crate::gpu_submit::configure_canvas(&surface, &gpu.device, &config);
    CanvasGpu::Ready {
        surface,
        config,
        generation,
    }
}

thread_local! {
    static REFUSED_WARNED: Cell<bool> = const { Cell::new(false) };
}

fn warn_refused_once(why: &str) {
    if !REFUSED_WARNED.with(|w| w.replace(true)) {
        tracing::warn!(
            "a RenderSurface canvas would not take a WebGPU context ({why}); its GPU frames are \
             not drawn. Was another context made on it (canvas_element().get_context(..), or a \
             submit_frame before the GPU render callback was set)?"
        );
    }
}
