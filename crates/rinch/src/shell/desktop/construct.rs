//! Making a [`WgpuRenderer`], and detaching and attaching its surface.

use std::sync::Arc;

use rinch_platform::PlatformRenderer;
use wgpu::{Adapter, TextureFormat};
#[cfg(test)]
use wgpu::{Device, PresentMode, Queue};
use winit::window::Window;

use super::{
    AttachStack, GPU_INIT, GpuInit, GpuStartError, PartialTargetIdle, SurfaceImages,
    UiTextureState, WgpuRenderer, attach_stack, detached_configuration, new_instance,
    pacing_outcomes, publish_gpu_stack, request_rinch_device, retarget_present_mode,
    shared_gpu_stack, surface_configuration, window_surface,
};
use crate::shell::gpu_device::DeviceWatch;
use crate::shell::renderer::{self, AdapterUse, Renderer};

/// `Err` when the device was lost while a renderer was being set up on it. The
/// error scopes around the setup do not say: wgpu gives a device-lost error to
/// none, only to the device-lost callback `watch` set. (`None`: a device that
/// is shared already, whose loss the slot or the app hears of.)
fn lost_in_setup(watch: Option<&DeviceWatch>) -> Result<(), String> {
    match watch.and_then(DeviceWatch::loss) {
        Some(loss) => Err(format!(
            "the GPU device was lost while it was being set up ({loss})"
        )),
        None => Ok(()),
    }
}

impl WgpuRenderer {
    /// Create a new GPU renderer for the given window.
    ///
    /// # Panics
    ///
    /// When the GPU cannot start; [`Self::try_new`] reports that instead.
    pub fn new(window: &dyn Window, width: u32, height: u32) -> Self {
        Self::try_new(window, width, height).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Create a new GPU renderer for the given window, or say why the GPU
    /// cannot present to it: no window handle, no surface, no adapter that can
    /// present to the surface, no device, or a validation error or the
    /// device's loss while configuring the surface and building Vello's
    /// pipelines. Nothing is
    /// published through [`gpu_handle`](super::gpu_handle) unless it succeeds.
    ///
    /// # Panics
    ///
    /// With [`crate::App::external_gpu`], when the supplied adapter cannot
    /// present to the window surface: that is a configuration error in the
    /// app, not a missing GPU.
    pub fn try_new(window: &dyn Window, width: u32, height: u32) -> Result<Self, String> {
        Self::try_new_transparent(window, width, height, false)
    }

    /// [`Self::try_new`] for a window that may be transparent
    /// (`WindowProps::transparent`): the surface is then composited with its
    /// alpha, where the platform allows, so what the app leaves unpainted
    /// shows the desktop behind it. `wgpu::CompositeAlphaMode::Auto` picks
    /// `Opaque` on Vulkan, which painted it black.
    pub fn try_new_transparent(
        window: &dyn Window,
        width: u32,
        height: u32,
        transparent: bool,
    ) -> Result<Self, String> {
        Self::try_new_for(window, width, height, transparent, Renderer::Gpu)
            .map_err(|e| e.to_string())
    }

    /// [`Self::try_new_transparent`] for the renderer `choice`, which decides
    /// whether a software adapter is used ([`renderer::adapter_use`], #2436):
    /// under [`Renderer::Auto`] a CPU adapter is declined as soon as wgpu
    /// offers it, before a device or Vello's pipelines are made, so the
    /// window presents with rinch's software renderer without paying the
    /// software driver's start-up first. [`Renderer::Gpu`] uses any adapter.
    pub(crate) fn try_new_for(
        window: &dyn Window,
        width: u32,
        height: u32,
        transparent: bool,
        choice: Renderer,
    ) -> Result<Self, GpuStartError> {
        let width = width.max(1);
        let height = height.max(1);

        let gpu_init = GPU_INIT.get();
        // Every window presents with one device: the embedder's, or the one
        // rinch made for its first window. A window re-created by hide/show
        // used to request a second device while `gpu_handle()` kept the
        // first, so a `RenderSurface` GPU frame was drawn on one device and
        // registered with a renderer on the other.
        let shared = shared_gpu_stack(gpu_init);
        let external = matches!(gpu_init, Some(GpuInit::External(_)));

        // Instance: reuse the embedder's when an external device is supplied
        // (the surface must come from the instance the adapter/device belong to);
        // otherwise create rinch's own.
        //
        // Default to GPU-only backends (Vulkan/Metal/DX12). Skip GL/GLES probing
        // which loads Mesa gallium + LLVM (~70MB RSS) but can't run Vello anyway
        // (Vello requires compute shaders). WGPU_BACKEND env var still overrides.
        let instance = match &shared {
            Some((instance, ..)) => instance.clone(),
            None => new_instance(),
        };

        let surface = window_surface(&instance, window)?;

        // Adapter: adopt the embedder's, or pick a surface-compatible one.
        let adapter: Arc<Adapter> = match &shared {
            Some((_, adapter, ..)) if external => {
                assert!(
                    adapter.is_surface_supported(&surface),
                    "App::external_gpu: the supplied adapter cannot present to \
                     rinch's window surface. The adapter/device must be created from an \
                     adapter that supports the target window (create the adapter with a \
                     compatible surface, or use App::gpu_config to let rinch own the device)."
                );
                adapter.clone()
            }
            Some((_, adapter, ..)) => {
                if !adapter.is_surface_supported(&surface) {
                    return Err(format!(
                        "the shared GPU adapter {:?} cannot present to this window",
                        adapter.get_info().name
                    )
                    .into());
                }
                adapter.clone()
            }
            None => Arc::new(
                crate::gpu_preference::request_adapter(&instance, Some(&surface))
                    .map_err(|e| format!("Failed to find adapter: {e}"))?,
            ),
        };

        let info = adapter.get_info();
        if renderer::adapter_use(choice, gpu_init.is_some(), &info) == AdapterUse::Decline {
            return Err(GpuStartError::DeclinedCpuAdapter(Box::new(info)));
        }

        let (surface_config, present_modes) =
            surface_configuration(&surface, &adapter, width, height, transparent)?;
        let format = surface_config.format;

        // Device/Queue: adopt the embedder's, or create one — optionally with
        // the embedder's extra features/limits (issue #57) and the optional
        // features the adapter has (#2085). On surfaces that only offer
        // Bgra8Unorm (X11 on NVIDIA, notably) `BGRA8UNORM_STORAGE` is added
        // where the adapter has it: any storage-texture use of the surface
        // format needs it. A device made here is watched for its loss from now
        // on.
        let (device, queue, life, watch) = match (&shared, gpu_init) {
            (Some((_, _, device, queue, life)), _) => {
                (device.clone(), queue.clone(), life.clone(), None)
            }
            (None, other) => {
                let config = match other {
                    Some(GpuInit::Config(cfg)) => Some(&**cfg),
                    _ => None,
                };
                let (raw_device, raw_queue) = request_rinch_device(&adapter, format, config)?;
                let watch = DeviceWatch::new(&raw_device);
                let life = watch.life().clone();
                (Arc::new(raw_device), Arc::new(raw_queue), life, Some(watch))
            }
        };

        // wgpu reports errors in what follows (configuring the surface,
        // creating the texture, compiling Vello's shaders) through the device's
        // error handler, which panics by default. Scope them so a device that
        // cannot do the work is an `Err` like every step above.
        let out_of_memory_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);

        let configured =
            crate::gpu_submit::configure(&life, &surface, &device, &queue, &surface_config);

        // Vello's compute shaders only write rgba8unorm storage textures, so
        // the intermediate render texture is ALWAYS Rgba8Unorm regardless of
        // the surface format. When the surface is also Rgba8Unorm we present
        // with a plain copy; otherwise (e.g. Bgra8Unorm — X11/NVIDIA surfaces
        // commonly offer nothing else) render_scene blits through the layer
        // compositor's sampling pass, which swizzles for free.
        let render_texture =
            Self::create_render_texture(&device, TextureFormat::Rgba8Unorm, width, height);

        let renderer =
            crate::gpu_init::new_renderer(&device, crate::gpu_antialiasing::scene_aa_support());

        let validation = pollster::block_on(validation_scope.pop());
        let out_of_memory = pollster::block_on(out_of_memory_scope.pop());
        lost_in_setup(watch.as_deref())?;
        if let Some(e) = validation.or(out_of_memory) {
            return Err(format!("the GPU device cannot present this window: {e}").into());
        }
        let renderer = renderer.map_err(|e| format!("Failed to create Vello renderer: {e}"))?;

        // Publish the shared GPU handle for external renderers, now that the
        // device is known to work.
        publish_gpu_stack(
            &instance,
            &adapter,
            &device,
            &queue,
            &life,
            watch.as_deref(),
        );

        renderer::log_adapter(&info, format);

        Ok(Self {
            renderer,
            render_texture,
            surface: Some(surface),
            surface_config,
            device,
            queue,
            layer_compositor: None,
            layer_uploader: None,
            composite_layers: Vec::new(),
            surface_images: SurfaceImages::default(),
            split: Default::default(),
            split_compositor: None,
            gpu_layers: Vec::new(),
            texture_holds: Vec::new(),
            composited_texture: None,
            ui_state: UiTextureState::default(),
            partial_target: None,
            partial_target_idle: PartialTargetIdle::default(),
            present_modes,
            reconfigure: !configured,
            configure_failed: !configured,
            hands_over_frames: false,
            own_stack: None,
            pacing: Default::default(),
            presented: false,
            held: false,
            life,
            in_flight: Default::default(),
            #[cfg(test)]
            stand_in: None,
        })
    }

    /// Whether this renderer holds anything of the document it presented
    /// beyond what its next full frame replaces: split slices or registered
    /// `RenderSurface` frames (#1865, #1768). One that holds none can present
    /// another document (a popup's, #2552) after [`Self::attach_window`].
    pub(crate) fn holds_document_state(&self) -> bool {
        !self.split.is_empty()
            || !self.surface_images.by_surface.is_empty()
            || !self.composite_layers.is_empty()
            || !self.gpu_layers.is_empty()
    }

    /// Stop presenting to the window this renderer was made for, which is
    /// about to be destroyed (a hide, #2545): its surface goes, and so do
    /// the compositors, the composited texture and the partial-frame target
    /// (each made again when first needed, and each up to a surface's worth
    /// of GPU memory while the window is hidden). Vello's renderer and its
    /// pipelines, what a show would otherwise build again, stay for
    /// [`Self::attach_window`] to present with at the next show.
    pub(crate) fn detach_surface(&mut self) {
        self.surface = None;
        self.configure_failed = false;
        self.pacing.detach();
        self.layer_compositor = None;
        self.split_compositor = None;
        self.composited_texture = None;
        self.partial_target = None;
        // A present that was held will not go out.
        self.texture_holds.clear();
    }

    /// Present to `window` with this renderer, which [`Self::detach_surface`]
    /// took off a window (#2545): a surface is made for `window` from the
    /// instance the renderer's device came from and configured as
    /// [`Self::try_new_for`] configures one, and nothing else is built again.
    /// Building Vello's renderer is most of what a new `WgpuRenderer` costs
    /// (about 52 M instructions, with the shader translation cached),
    /// against a few for a surface. The next frame is a full one, as a new
    /// renderer's first is.
    ///
    /// `Err` when the shared adapter cannot present to the new window or the
    /// surface cannot be configured; the renderer is left detached, and the
    /// caller builds a new one.
    pub(crate) fn attach_window(
        &mut self,
        window: &dyn Window,
        width: u32,
        height: u32,
        transparent: bool,
    ) -> Result<(), String> {
        let (width, height) = (width.max(1), height.max(1));
        let shared = shared_gpu_stack(GPU_INIT.get());
        let shared_device_is_ours = shared
            .as_ref()
            .map(|(_, _, device, ..)| Arc::ptr_eq(device, &self.device));
        let (instance, adapter) =
            match attach_stack(self.own_stack.is_some(), shared_device_is_ours) {
                AttachStack::Own => {
                    let (instance, adapter, _) = self.own_stack.clone().expect("an own stack");
                    (instance, adapter)
                }
                AttachStack::Shared => {
                    let (instance, adapter, ..) = shared.expect("a shared stack");
                    (instance, adapter)
                }
                AttachStack::Refuse(why) => return Err(why.into()),
            };
        let surface = window_surface(&instance, window)?;
        if !adapter.is_surface_supported(&surface) {
            return Err(format!(
                "the shared GPU adapter {:?} cannot present to this window",
                adapter.get_info().name
            ));
        }
        let (config, present_modes) =
            surface_configuration(&surface, &adapter, width, height, transparent)?;
        let out_of_memory_scope = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation_scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let configured =
            crate::gpu_submit::configure(&self.life, &surface, &self.device, &self.queue, &config);
        let validation = pollster::block_on(validation_scope.pop());
        let out_of_memory = pollster::block_on(out_of_memory_scope.pop());
        // A device of its own may have been lost now, or while hidden.
        let watch = self.own_stack.as_ref().map(|(.., watch)| &**watch);
        lost_in_setup(watch)?;
        if let Some(e) = validation.or(out_of_memory) {
            return Err(format!("the GPU device cannot present this window: {e}"));
        }
        let resized = (config.width, config.height)
            != (self.surface_config.width, self.surface_config.height);
        self.surface = Some(surface);
        self.surface_config = config;
        self.present_modes = present_modes;
        self.reconfigure = !configured;
        self.configure_failed = !configured;
        if resized {
            self.render_texture =
                Self::create_render_texture(&self.device, TextureFormat::Rgba8Unorm, width, height);
        }
        // What the document changed while hidden was never painted into the
        // UI texture: the first frame on the new surface is a full one.
        self.ui_state = UiTextureState::default();
        // A device of its own now presents: it is the shared one (#2633).
        if let Some((instance, adapter, watch)) = self.own_stack.take() {
            publish_gpu_stack(
                &instance,
                &adapter,
                &self.device,
                &self.queue,
                &self.life,
                Some(&watch),
            );
        }
        Ok(())
    }

    /// A renderer with no window yet, for a hidden window the app prepares
    /// (`prepare_current_window`, #2633): what [`Self::try_new_for`] builds —
    /// the device (the shared one when there is one), Vello's renderer and
    /// its pipelines, a UI texture of `width` x `height` — less the surface,
    /// which [`Self::attach_window`] makes when the window is shown. Frames
    /// rendered before then go into the UI texture and are never presented
    /// ([`Self::present`] has no surface to present to).
    ///
    /// With no window to ask, the adapter is the one the app's
    /// [`GpuPreference`](crate::GpuPreference) picks among all adapters
    /// (no surface to check them against), and
    /// the device is requested as for a `Bgra8Unorm` surface
    /// (`BGRA8UNORM_STORAGE` where the adapter has it), since the surface
    /// format is not known yet. Should that adapter not present to the
    /// window, the show builds a renderer as before.
    pub(crate) fn try_new_offscreen(
        width: u32,
        height: u32,
        choice: Renderer,
    ) -> Result<Self, GpuStartError> {
        let (width, height) = (width.max(1), height.max(1));
        let gpu_init = GPU_INIT.get();
        let shared = shared_gpu_stack(gpu_init);
        let (instance, adapter, device, queue, life, watch) = match shared {
            Some((instance, adapter, device, queue, life)) => {
                (instance, adapter, device, queue, life, None)
            }
            None => {
                let instance = new_instance();
                let adapter = Arc::new(
                    crate::gpu_preference::request_adapter(&instance, None)
                        .map_err(|e| format!("Failed to find adapter: {e}"))?,
                );
                let info = adapter.get_info();
                if renderer::adapter_use(choice, gpu_init.is_some(), &info) == AdapterUse::Decline {
                    return Err(GpuStartError::DeclinedCpuAdapter(Box::new(info)));
                }
                let config = match gpu_init {
                    Some(GpuInit::Config(cfg)) => Some(&**cfg),
                    _ => None,
                };
                let (device, queue) =
                    request_rinch_device(&adapter, TextureFormat::Bgra8Unorm, config)?;
                renderer::log_adapter(&info, TextureFormat::Rgba8Unorm);
                let watch = DeviceWatch::new(&device);
                (
                    instance,
                    adapter,
                    Arc::new(device),
                    Arc::new(queue),
                    watch.life().clone(),
                    Some(watch),
                )
            }
        };
        let out_of_memory_scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let render_texture =
            Self::create_render_texture(&device, TextureFormat::Rgba8Unorm, width, height);
        let renderer =
            crate::gpu_init::new_renderer(&device, crate::gpu_antialiasing::scene_aa_support());
        let validation = pollster::block_on(validation_scope.pop());
        let out_of_memory = pollster::block_on(out_of_memory_scope.pop());
        lost_in_setup(watch.as_deref())?;
        if let Some(e) = validation.or(out_of_memory) {
            return Err(format!("the GPU device cannot render this window: {e}").into());
        }
        let renderer = renderer.map_err(|e| format!("Failed to create Vello renderer: {e}"))?;
        // Not published: `gpu_handle()` names a device that presents, and
        // this adapter has not been asked whether it can (`own_stack`).
        Ok(Self {
            renderer,
            render_texture,
            surface: None,
            surface_config: detached_configuration(TextureFormat::Rgba8Unorm, width, height),
            device,
            queue,
            layer_compositor: None,
            layer_uploader: None,
            composite_layers: Vec::new(),
            surface_images: SurfaceImages::default(),
            split: Default::default(),
            split_compositor: None,
            gpu_layers: Vec::new(),
            texture_holds: Vec::new(),
            composited_texture: None,
            ui_state: UiTextureState::default(),
            partial_target: None,
            partial_target_idle: PartialTargetIdle::default(),
            present_modes: Vec::new(),
            reconfigure: false,
            configure_failed: false,
            hands_over_frames: false,
            own_stack: watch.map(|watch| (instance, adapter, watch)),
            pacing: Default::default(),
            presented: false,
            held: false,
            life,
            in_flight: Default::default(),
            #[cfg(test)]
            stand_in: None,
        })
    }

    /// Whether this renderer's device, one it made for itself and no window
    /// has presented with yet, is lost. The event loop hears of the loss of
    /// the published device only, so nothing replaces this one but whoever
    /// needs the renderer next.
    pub(crate) fn lost_its_own_device(&self) -> bool {
        self.own_stack.is_some() && self.life.is_lost()
    }

    /// Size the UI texture of a renderer with no surface (a hidden window's,
    /// #2633) to `width` x `height` device pixels, as a resize would; a
    /// no-op at the size it has. The surface [`Self::attach_window`] makes
    /// later is configured at the window's size then.
    pub(crate) fn size_detached(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        if self.surface.is_none()
            && (self.surface_config.width, self.surface_config.height) != (width, height)
        {
            self.resize(width, height);
        }
    }

    /// A renderer with no window, for tests that drive [`Self::compose_into`]
    /// with a texture standing in for the swapchain's (#2215): `format` is
    /// the surface format it pretends to have, opaque.
    #[cfg(test)]
    pub(crate) fn offscreen(
        device: Arc<Device>,
        queue: Arc<Queue>,
        width: u32,
        height: u32,
        format: TextureFormat,
    ) -> Self {
        let renderer =
            crate::gpu_init::new_renderer(&device, crate::gpu_antialiasing::scene_aa_support())
                .expect("vello");
        let render_texture =
            Self::create_render_texture(&device, TextureFormat::Rgba8Unorm, width, height);
        let life = Default::default();
        Self {
            renderer,
            render_texture,
            surface: None,
            surface_config: detached_configuration(format, width, height),
            device,
            queue,
            layer_compositor: None,
            layer_uploader: None,
            composite_layers: Vec::new(),
            surface_images: SurfaceImages::default(),
            split: Default::default(),
            split_compositor: None,
            gpu_layers: Vec::new(),
            texture_holds: Vec::new(),
            composited_texture: None,
            ui_state: UiTextureState::default(),
            partial_target: None,
            partial_target_idle: PartialTargetIdle::default(),
            present_modes: vec![PresentMode::Fifo],
            reconfigure: false,
            configure_failed: false,
            hands_over_frames: false,
            own_stack: None,
            pacing: Default::default(),
            presented: false,
            held: false,
            life,
            in_flight: Default::default(),
            #[cfg(test)]
            stand_in: None,
        }
    }

    /// Turn vsync on or off for this window's surface (#2095), and say what
    /// the surface does now. The surface is configured with the new mode at
    /// the next `Self::present`, before it acquires a frame, so no frame is
    /// held while it changes; the UI texture, the split slices and the frames
    /// Vello has in flight are not touched, and the next present shows the
    /// UI texture as it is.
    pub fn set_vsync(&mut self, on: bool) -> crate::window::Presentation {
        let (presentation, changed) = retarget_present_mode(
            &mut self.surface_config.present_mode,
            on,
            &self.present_modes,
        );
        self.reconfigure |= changed;
        presentation
    }

    /// What this window's surface does with vsync on and with it off.
    pub(crate) fn pacing_outcomes(&self) -> crate::window::PacingOutcomes {
        pacing_outcomes(&self.present_modes)
    }
}
