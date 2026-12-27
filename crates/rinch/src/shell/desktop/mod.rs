//! Desktop backend: winit window + wgpu renderer.
//!
//! This module implements the [`PlatformRenderer`](rinch_platform::PlatformRenderer)
//! trait from `rinch-platform` for the native desktop target using wgpu/vello
//! for GPU rendering. The window it draws into, the
//! [`PlatformWindow`](rinch_platform::PlatformWindow) over winit, is the
//! shell's [`WinitWindow`], re-exported here.

use std::sync::{Arc, OnceLock};

use rinch_platform::CompositeLayer;
use vello::Renderer as VelloRenderer;
use wgpu::{
    Adapter, Backends, Device, Features, Instance, InstanceDescriptor, Limits, MemoryHints,
    PresentMode, Queue, Surface, SurfaceConfiguration, Texture, TextureFormat, TextureUsages,
    TextureView,
};
use winit::window::Window;

// The device configuration both GPU render-callback halves take (#1768): the
// same types on the web (`rinch::web_gpu`), so they live in `gpu_device`.
pub use crate::gpu_device::{ExternalGpu, RinchGpuConfig};
pub(crate) use crate::gpu_device::{device_features, device_limits};

mod construct;
mod paint;
mod partial_frame;
mod platform_renderer;
mod present;
mod present_mode;

#[cfg(test)]
mod alpha_mode_tests;
/// #2095: the present mode for a vsync request, and #2085: the features a
/// device is requested with. Pure, so no GPU is needed.
#[cfg(test)]
mod pacing_and_features_tests;
#[cfg(test)]
mod presented_texture_tests;

#[cfg(test)]
pub(crate) use partial_frame::PARTIAL_TARGET_IDLE_FRAMES;
#[cfg(test)]
pub(crate) use partial_frame::render_partial;
pub(crate) use partial_frame::{
    PartialFrame, PartialTargetIdle, UiTextureState, render_partial_into,
};
pub(crate) use platform_renderer::{
    PresentStep, SurfaceImages, present_step, presented_frame, surface_alpha_mode, ui_base_color,
};
pub(crate) use present_mode::{
    apply_vsync_to, choose_present_mode, pacing_outcomes, retarget_present_mode,
};
// One window type (#3788): this path once named a second copy, without the
// app's zoom in its scale or the `Drop` that forgets a failed Windows touchpad
// setup (#3686).
pub use crate::shell::window::WinitWindow;

/// Why [`WgpuRenderer::try_new_for`] made no renderer.
#[derive(Debug)]
pub(crate) enum GpuStartError {
    /// The renderer choice declined the only adapter that can present, a
    /// software driver ([`crate::shell::renderer::adapter_use`], #2436). Its info, for the
    /// log.
    DeclinedCpuAdapter(Box<wgpu::AdapterInfo>),
    /// The GPU could not start, and why.
    Failed(String),
}

impl From<String> for GpuStartError {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

impl std::fmt::Display for GpuStartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DeclinedCpuAdapter(info) => write!(
                f,
                "the only GPU adapter that can present, {:?}, is a software driver",
                info.name
            ),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

// ── GpuHandle ────────────────────────────────────────────────────────────────

/// Shared GPU device, queue, and adapter handle.
///
/// Exposed after rinch creates (or adopts) the wgpu renderer so external code
/// (e.g., a game engine running on a background thread) can share the same GPU
/// device for zero-copy texture compositing. The `adapter` is included so an
/// embedder can introspect real device features/limits (e.g. to clamp buffer
/// sizes against `adapter.limits()`).
///
/// The device is replaced after a device loss (#1788): [`Self::generation`]
/// says which one this is. See [`gpu_handle`].
#[derive(Clone)]
pub struct GpuHandle {
    pub device: Arc<Device>,
    pub queue: Arc<Queue>,
    pub adapter: Arc<Adapter>,
    /// Stamped when the handle is published ([`GpuSlot::publish`](super::gpu_device::GpuSlot::publish)).
    pub(crate) generation: u64,
    /// Whether the device is known to be lost, which a poll asks first.
    pub(crate) life: DeviceLife,
}

use crate::device_life::DeviceLife;

#[allow(deprecated)] // re-exported for the apps that still call it
pub use super::gpu_device::note_external_gpu_lost;
use super::gpu_device::{DeviceWatch, GPU};
pub use super::gpu_device::{
    ExternalGpuLossReporter, gpu_generation, gpu_handle, on_gpu_device_replaced,
    replace_external_gpu,
};

/// An instance, the adapter, device and queue made from it, and the device's
/// life.
type GpuStack = (Instance, Arc<Adapter>, Arc<Device>, Arc<Queue>, DeviceLife);

/// The GPU stack a new window must present with, when one is already shared:
/// the one published for the windows before it (rinch's own, or the
/// embedder's), or else the embedder's ([`App::external_gpu`](crate::App::external_gpu),
/// or the replacement it handed over, #1788). `None` before rinch's first
/// window, and after a device loss until a window makes the next device.
fn shared_gpu_stack(gpu_init: Option<&GpuInit>) -> Option<GpuStack> {
    if let Some((instance, handle)) = GPU.stack() {
        let h = handle;
        return Some((instance, h.adapter, h.device, h.queue, h.life));
    }
    match gpu_init {
        Some(GpuInit::External(configured)) => {
            let (g, life) = GPU.external_source(configured);
            Some((g.instance, g.adapter, g.device, g.queue, life))
        }
        _ => None,
    }
}

/// The stack the app gave [`App::external_gpu`](crate::App::external_gpu), if
/// it started with one.
pub(crate) fn configured_external_gpu() -> Option<&'static ExternalGpu> {
    match GPU_INIT.get() {
        Some(GpuInit::External(gpu)) => Some(gpu),
        _ => None,
    }
}

/// [`shared_gpu_stack`] as a window made with rinch's own device sees it.
#[cfg(test)]
pub(crate) fn shared_gpu_stack_for_tests() -> Option<GpuStack> {
    shared_gpu_stack(None)
}

/// Publish a device as the shared GPU handle, for a test that has no window
/// (the first publish wins, as at runtime). Returns the published handle.
#[cfg(test)]
pub(crate) fn gpu_handle_for_tests(make: impl FnOnce() -> (Instance, GpuHandle)) -> GpuHandle {
    if let Some(handle) = GPU.handle() {
        return handle;
    }
    let (instance, handle) = make();
    GPU.publish(instance, handle);
    GPU.handle().expect("published")
}

// ── GPU device injection (issue #57) ──────────────────────────────────────────

/// The optional features the app asked for through
/// [`App::gpu_config`](crate::App::gpu_config); empty for any other start.
fn requested_optional_features() -> Features {
    match GPU_INIT.get() {
        Some(GpuInit::Config(cfg)) => cfg.optional_features,
        _ => Features::empty(),
    }
}

impl GpuHandle {
    /// A handle for `device`, not yet published (its generation is `0`).
    pub(crate) fn new(device: Arc<Device>, queue: Arc<Queue>, adapter: Arc<Adapter>) -> Self {
        Self {
            device,
            queue,
            adapter,
            generation: 0,
            life: DeviceLife::default(),
        }
    }

    /// This handle with the `life` its device has already.
    pub(crate) fn with_life(self, life: DeviceLife) -> Self {
        Self { life, ..self }
    }

    /// Which device this is (#1788): `1` for the first one published, higher
    /// for each that replaced it. Compare it with [`gpu_generation`] to tell
    /// whether this device is still the shared one; a
    /// [`GpuSurfaceFrame`](crate::render_surface::GpuSurfaceFrame) carries
    /// the same number.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Which of [`RinchGpuConfig::optional_features`] the device has (#2085):
    /// the ones the adapter supported. Empty when the app asked for none, and
    /// with [`App::external_gpu`](crate::App::external_gpu), whose device is
    /// the app's own (read `device.features()` there).
    pub fn granted_optional_features(&self) -> Features {
        self.device.features() & requested_optional_features()
    }
}

/// The size of every memory block wgpu's allocator opens for rinch's device:
/// fixed, so that what is reserved follows what is allocated, where
/// `MemoryHints::MemoryUsage` let it double with each block open (8 to
/// 64 MiB). #2473 fixed it at 8 MiB: ui-zoo's VRAM fell from 72.4 to
/// 48.4 MiB (an 8..16 MiB range gave 56.4), the bar's and the editor's did
/// not change, and nothing measured cost more. 4 MiB now: with Vello's
/// 256-square first atlas, the mem-probe `monitor` scene settles at 69.6-69.9
/// MiB, from 75.3-75.5 (first frame 57.8 to 54.1), and paints no slower
/// (`docs/internals/memory-gpu.md`). A smaller block leaves less of each
/// block unused, and Vello's buffers past 4 MiB (`ptcl`, `segments`, the
/// render texture at large window sizes) become dedicated allocations, sized
/// to themselves. gpu-allocator opens no block under 4 MiB, so this is the
/// smallest it takes; wgpu asks half of it for host-visible blocks, which
/// that floor also raises to 4 MiB.
const DEVICE_MEMORY_BLOCK: std::ops::Range<u64> = (4 << 20)..(4 << 20);

/// Request rinch's own device from `adapter` for a surface of `format`, with
/// the app's [`RinchGpuConfig`] (#57, #2085), or the defaults without one.
pub(crate) fn request_rinch_device(
    adapter: &Adapter,
    format: TextureFormat,
    config: Option<&RinchGpuConfig>,
) -> Result<(Device, Queue), String> {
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
    let features = device_features(
        required,
        optional,
        adapter.features(),
        format == TextureFormat::Bgra8Unorm,
    )
    .map_err(|missing| {
        format!(
            "Failed to create device: the adapter {:?} lacks the features \
             App::gpu_config requires: {missing:?} (request them in \
             `optional_features` to go without them where they are missing)",
            adapter.get_info().name
        )
    })?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("rinch-dom device"),
        required_features: features,
        required_limits: limits,
        memory_hints: MemoryHints::Manual {
            suballocated_device_memory_block_size: DEVICE_MEMORY_BLOCK,
        },
        trace: wgpu::Trace::default(),
        experimental_features: wgpu::ExperimentalFeatures::default(),
    }))
    .map_err(|e| {
        format!(
            "Failed to create device (the adapter may not support the \
             features/limits requested via App::gpu_config): {e}"
        )
    })
}

/// How the desktop `WgpuRenderer` should obtain its GPU device.
pub(crate) enum GpuInit {
    /// rinch creates the device with the given extra features/limits.
    /// Boxed: wgpu 30's `Limits` make the config much larger than `External`.
    Config(Box<RinchGpuConfig>),
    /// The embedder supplies the whole GPU stack.
    External(ExternalGpu),
}

static GPU_INIT: OnceLock<GpuInit> = OnceLock::new();

/// Install the GPU initialization strategy. Must be called before the runtime
/// creates its window (i.e. before `run_*`). A second call is ignored.
pub(crate) fn set_gpu_init(init: GpuInit) {
    let _ = GPU_INIT.set(init);
}

/// Whether the app configured the GPU device itself (`App::gpu_config` or
/// `App::external_gpu`). Such an app gets no fallback to software when the GPU
/// will not start (`shell::renderer::on_gpu_failure`).
pub(crate) fn gpu_init_installed() -> bool {
    GPU_INIT.get().is_some()
}

/// A GPU texture layer for zero-copy compositing.
///
/// Unlike [`CompositeLayer`] which carries CPU pixel data, this provides
/// a wgpu `TextureView` that the compositor reads directly — no upload needed.
pub struct GpuTextureLayer {
    /// The texture view to composite.
    pub view: TextureView,
    /// Viewport rectangle in physical pixels: (x, y, w, h).
    pub viewport: (f32, f32, f32, f32),
    /// Border radii in physical pixels: [tl, tr, br, bl].
    pub border_radius: [f32; 4],
    /// Optional clip rectangle from overflow ancestor in physical pixels: (x, y, w, h).
    pub clip_rect: Option<(f32, f32, f32, f32)>,
}

/// The instance rinch makes its own device from. GPU-only backends
/// (Vulkan/Metal/DX12) by default: GL/GLES probing loads Mesa gallium + LLVM
/// (~70MB RSS) and cannot run Vello anyway (Vello requires compute shaders).
/// `WGPU_BACKEND` still overrides.
fn new_instance() -> Instance {
    let backends =
        Backends::from_env().unwrap_or(Backends::VULKAN | Backends::METAL | Backends::DX12);
    Instance::new(InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        backend_options: wgpu::BackendOptions::from_env_or_default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: None,
    })
}

/// Publish a device that is known to work as the shared GPU handle, with
/// the instance it came from. The first publish wins, until a device loss
/// retires it (#1788): a window presenting with the one already published
/// publishes nothing. `watch` is rinch's on a device it made; the app's own
/// (`None`) it leaves to the app, whose device-lost callback rinch's would
/// replace.
fn publish_gpu_stack(
    instance: &Instance,
    adapter: &Arc<Adapter>,
    device: &Arc<Device>,
    queue: &Arc<Queue>,
    life: &DeviceLife,
    watch: Option<&DeviceWatch>,
) {
    let handle =
        GpuHandle::new(device.clone(), queue.clone(), adapter.clone()).with_life(life.clone());
    if let Some(generation) = GPU.publish(instance.clone(), handle)
        && let Some(watch) = watch
    {
        GPU.watch(device, watch, generation);
    }
}

/// Which instance and adapter [`WgpuRenderer::attach_window`] makes a
/// window's surface with.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AttachStack {
    /// The renderer's own, unpublished (a hidden window's preparation built
    /// it with no window, #2633); published once the surface is configured.
    Own,
    /// The published one.
    Shared,
    /// Neither: the caller builds a new renderer, for this window.
    Refuse(&'static str),
}

/// [`AttachStack`] for a renderer that has a stack of its own (`own`) or
/// not, when a stack is published (`Some`: whether its device is the
/// renderer's) or none is. An own stack is used only while no other device
/// has been published since it was made: a window presenting with a second
/// device would draw a `RenderSurface` frame on one device and register it
/// on the other (#1768 review).
pub(crate) fn attach_stack(own: bool, shared_device_is_ours: Option<bool>) -> AttachStack {
    match (own, shared_device_is_ours) {
        (true, None) => AttachStack::Own,
        (true, Some(true)) | (false, Some(_)) => AttachStack::Shared,
        (true, Some(false)) => {
            AttachStack::Refuse("another GPU device was published since this renderer was made")
        }
        (false, None) => AttachStack::Refuse("no GPU device is shared yet to present with"),
    }
}

/// The configuration a renderer with no surface keeps: `format` and the
/// size its UI texture is rendered at, opaque, `Fifo`. Replaced by the
/// window's own when [`WgpuRenderer::attach_window`] gives it a surface.
fn detached_configuration(format: TextureFormat, width: u32, height: u32) -> SurfaceConfiguration {
    SurfaceConfiguration {
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_DST,
        format,
        width,
        height,
        present_mode: PresentMode::Fifo,
        desired_maximum_frame_latency: 2,
        alpha_mode: wgpu::CompositeAlphaMode::Opaque,
        view_formats: vec![],
        color_space: wgpu::SurfaceColorSpace::Auto,
    }
}

// ── WgpuRenderer ─────────────────────────────────────────────────────────────

/// A surface on `window`, made from `instance`.
fn window_surface(instance: &Instance, window: &dyn Window) -> Result<Surface<'static>, String> {
    use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(
            window
                .display_handle()
                .map_err(|e| format!("no display handle for a GPU surface: {e}"))?
                .as_raw(),
        ),
        raw_window_handle: window
            .window_handle()
            .map_err(|e| format!("no window handle for a GPU surface: {e}"))?
            .as_raw(),
    };
    // SAFETY: The window outlives the surface — drop order in WgpuRenderer
    // ensures surface is dropped before the window, and a hide drops it
    // before the window it was made on (`WgpuRenderer::detach_surface`).
    unsafe { instance.create_surface_unsafe(target) }
        .map_err(|e| format!("Failed to create surface: {e}"))
}

/// How a window's `surface` is configured on `adapter`'s device: its format
/// (`Rgba8Unorm` where offered, else `Bgra8Unorm`, else the first), the
/// alpha mode for a `transparent` window, and vsync as the app asked
/// (#2095); with the present modes the surface offers.
fn surface_configuration(
    surface: &Surface<'static>,
    adapter: &Adapter,
    width: u32,
    height: u32,
    transparent: bool,
) -> Result<(SurfaceConfiguration, Vec<PresentMode>), String> {
    let caps = surface.get_capabilities(adapter);
    let alpha_mode = surface_alpha_mode(transparent, &caps.alpha_modes);
    let format = if caps.formats.contains(&TextureFormat::Rgba8Unorm) {
        TextureFormat::Rgba8Unorm
    } else if caps.formats.contains(&TextureFormat::Bgra8Unorm) {
        TextureFormat::Bgra8Unorm
    } else {
        *caps.formats.first().ok_or_else(|| {
            format!(
                "the adapter {:?} offers no format for this window's surface",
                adapter.get_info().name
            )
        })?
    };
    let config = SurfaceConfiguration {
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_DST,
        format,
        width,
        height,
        // Vsync on unless the app turned it off (#2095).
        present_mode: choose_present_mode(crate::window::vsync_requested(), &caps.present_modes),
        desired_maximum_frame_latency: 2,
        alpha_mode,
        view_formats: vec![],
        color_space: wgpu::SurfaceColorSpace::Auto,
    };
    Ok((config, caps.present_modes))
}

/// Desktop GPU renderer backed by wgpu + vello.
///
/// Field order matters for drop safety: resources that reference the device
/// (`renderer`, `render_texture`) must be declared before `device`/`queue`
/// so they are dropped first (Rust drops fields in declaration order).
/// `surface` must drop before the window handle it references is freed.
pub struct WgpuRenderer {
    pub(crate) renderer: VelloRenderer,
    pub(crate) render_texture: Texture,
    /// `None` only for a renderer made without a window, in tests.
    pub(crate) surface: Option<Surface<'static>>,
    pub(crate) surface_config: SurfaceConfiguration,
    pub(crate) device: Arc<Device>,
    pub(crate) queue: Arc<Queue>,
    /// Layer compositor (created lazily when composite layers are first set).
    pub(crate) layer_compositor: Option<super::compositor::LayerCompositor>,
    /// Frame uploader (reusable texture for decoded frames).
    pub(crate) layer_uploader: Option<super::frame_upload::FrameUploader>,
    /// Active composite layers to render underneath the UI.
    pub(crate) composite_layers: Vec<CompositeLayer>,
    /// Active GPU texture layers for zero-copy compositing.
    pub(crate) gpu_layers: Vec<GpuTextureLayer>,
    /// The app textures the next composite reads (`gpu_layers`' and the split
    /// base slices' views), held until its submission has been made (#3894).
    pub(crate) texture_holds: Vec<crate::render_surface::TextureSource>,
    /// `RenderSurface` GPU frames registered with `renderer`, by surface id:
    /// the texture and the image it was registered as (#1768).
    surface_images: SurfaceImages,
    /// The split surfaces this window composites (#1865), their slices
    /// rendered; empty while nothing is split.
    pub(crate) split: super::split_frame::SplitFrame,
    pub(crate) split_compositor: Option<super::split_compositor::SplitCompositor>,
    /// Composited output texture (layers + UI) for screenshot capture.
    /// Created lazily, invalidated on resize.
    pub(crate) composited_texture: Option<Texture>,
    /// What `render_texture` holds (#1718). A partial frame updates it in
    /// place only while it holds a frame over the base colour this frame needs.
    ui_state: UiTextureState,
    /// The target a partial frame is rendered into, reused while it is big
    /// enough (sizes rounded up to [`PARTIAL_TARGET_STEP`](crate::shell::desktop::partial_frame::PARTIAL_TARGET_STEP)).
    pub(crate) partial_target: Option<Texture>,
    /// The frames since a partial frame used [`Self::partial_target`], which
    /// is dropped once they reach
    /// [`PARTIAL_TARGET_IDLE_FRAMES`](partial_frame::PARTIAL_TARGET_IDLE_FRAMES) (#3334).
    pub(crate) partial_target_idle: PartialTargetIdle,
    /// The present modes the surface offers (#2095).
    present_modes: Vec<PresentMode>,
    /// The surface is not configured at `surface_config` (its `present_mode`
    /// changed, or the last configure did not go through, #3891):
    /// [`Self::present`] configures it before acquiring a frame.
    reconfigure: bool,
    /// A configure did not go through since [`Self::check_frames`] was last
    /// asked, so a frame was not presented (#3891).
    configure_failed: bool,
    /// Whether this window's presented frames go to the app's
    /// `on_frame_composited` handlers (#2215): the app's window, not the
    /// DevTools window.
    pub(crate) hands_over_frames: bool,
    /// The instance and adapter, and the watch on the device, that a renderer
    /// built with no window made for itself (`try_new_offscreen`, #2633), not yet published: the adapter
    /// was chosen with no surface to ask, so it is published as the shared
    /// one only once it has presented to a window ([`Self::attach_window`]).
    /// Until then nothing is pinned, and a show it cannot present to builds
    /// a renderer on an adapter chosen for that window.
    own_stack: Option<(Instance, Arc<Adapter>, Arc<DeviceWatch>)>,
    /// The window this renderer presents to and whether a frame callback is
    /// outstanding there (#2669): see [`super::frame_pacing`].
    pub(crate) pacing: super::frame_pacing::FramePacing,
    /// Whether the last [`Self::paint_frame`] presented to the window's
    /// surface: a paint that staged an input region for its present commits
    /// it itself when none went out (#2741).
    pub(crate) presented: bool,
    /// Whether the last [`Self::paint_frame`]'s present was held for a frame
    /// callback (#2669): the frame goes out at the redraw that follows, and a
    /// region staged for it waits for that commit (#2741).
    pub(crate) held: bool,
    /// Whether [`Self::device`] is known to be lost. Every poll goes through
    /// it, and nothing more is drawn once it is lost.
    pub(crate) life: DeviceLife,
    /// The submissions that ended this renderer's recent frames, for the
    /// limit on frames in flight (#2688): see [`crate::gpu_frames_in_flight()`].
    pub(crate) in_flight: crate::gpu_frames_in_flight::FramesInFlight,
    /// Tests only: with no surface, [`Self::present`] presents to a new
    /// texture of the surface's size and keeps it here, as if it were the
    /// swapchain's (#2669).
    #[cfg(test)]
    pub(crate) stand_in: Option<Vec<Texture>>,
}
