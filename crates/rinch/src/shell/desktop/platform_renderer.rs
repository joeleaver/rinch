//! The [`PlatformRenderer`] impl, GPU layers, and what a frame is presented from.

use std::sync::Arc;

use peniko::Color;
use rinch_platform::{CompositeLayer, PlatformRenderer, RenderError};
use vello::{Renderer as VelloRenderer, Scene};
use wgpu::{Texture, TextureFormat};

use super::{GpuTextureLayer, WgpuRenderer};
use crate::shell::event_host::presenters::event_thread_tells_presenters;

impl PlatformRenderer for WgpuRenderer {
    fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        self.presenter.resize(width, height);
        if let Some(thread) = &self.thread
            && !event_thread_tells_presenters()
        {
            thread.mailbox().set_size(width, height);
        }
        self.render_texture = crate::partial_frame::create_render_texture(
            &self.device,
            TextureFormat::Rgba8Unorm,
            width,
            height,
        );
        self.ui_state.resized();
    }

    fn render_scene(
        &mut self,
        scene: &Scene,
        width: u32,
        height: u32,
        base_color: Color,
    ) -> Result<(), RenderError> {
        let Some(encoder) = self.begin_frame() else {
            return Ok(()); // a lost device: see `paint_frame`
        };
        let ui = self.render_ui(scene, width, height, base_color);
        ui.and_then(|()| {
            if self.life.is_lost() {
                return Ok(());
            }
            self.present(
                base_color,
                encoder,
                true,
                crate::shell::presenter::Painted::All,
            )
        })
        .or_else(|e| self.unless_lost(e))
    }

    fn set_composite_layers(&mut self, layers: Vec<CompositeLayer>) {
        self.composite_layers = Arc::new(layers);
    }

    fn has_composite_layers(&self) -> bool {
        !self.composite_layers.is_empty() || !self.gpu_layers.is_empty()
    }

    fn capture_screenshot(&self) -> Result<(u32, u32, Vec<u8>), RenderError> {
        #[cfg(feature = "debug")]
        {
            if let Some(thread) = &self.thread {
                return self.capture_from(thread);
            }
            let (w, h) = self.size();

            // The texture the window is presented from: the composited one
            // (layers + UI blended) while there are layers, else the UI
            // texture (#1799: the composited texture outlives its layers).
            let tex = presented_texture(
                self.presenter.composited_texture(),
                &self.render_texture,
                self.has_composite_layers() || !self.split.is_empty(),
            );

            // Ask the texture, not the surface. `composited_texture` is created
            // in the surface format, but `render_texture` is ALWAYS Rgba8Unorm
            // (Vello's storage-texture requirement) even when the surface is
            // Bgra8Unorm — so using the surface's format here made
            // `capture_texture_rgba` apply a BGRA→RGBA swizzle to bytes that
            // were already RGBA, and every screenshot on an X11/Bgra8Unorm
            // surface came out with red and blue swapped while the window on
            // screen was correct.
            let fmt = tex.format();

            let rgba = crate::shell::screenshot::capture_live_texture_rgba(
                &self.life,
                &self.device,
                &self.queue,
                tex,
                w,
                h,
                fmt,
            )
            .map_err(RenderError::Internal)?;
            Ok((w, h, rgba))
        }
        #[cfg(not(feature = "debug"))]
        {
            Err(RenderError::Internal(
                "Screenshot requires the 'debug' feature".into(),
            ))
        }
    }
}

impl WgpuRenderer {
    /// Set GPU texture layers for zero-copy compositing.
    ///
    /// These layers are composited alongside CPU pixel layers but skip
    /// the upload step — the compositor reads the TextureView directly.
    pub fn set_gpu_layers(&mut self, layers: Vec<GpuTextureLayer>) {
        self.gpu_layers = Arc::new(layers);
    }

    /// Hold the app textures this frame's layers and base slices read, in
    /// place of the last frame's, until the composite that reads them is
    /// submitted: past a present held for a frame callback too (#3894). Each
    /// comes with its surface's id, in the order of the GPU layers.
    pub(crate) fn hold_textures(
        &mut self,
        holds: Vec<(usize, crate::render_surface::TextureSource)>,
    ) {
        self.texture_holds = holds;
    }

    /// Apply a painted frame's split change (#1865): render the new slices.
    /// On a lost device they are not, which is no error ([`Self::paint_frame`]).
    pub fn apply_split(
        &mut self,
        change: crate::shell::split_frame::SplitChange,
    ) -> Result<(), String> {
        let (life, device, queue) = (&self.life, &self.device, &self.queue);
        let draws = !change.add.is_empty();
        if draws {
            self.paint_timer.open(life, device, queue);
        }
        let applied = self
            .split
            .apply(life, device, queue, &mut self.renderer, change);
        if applied.is_err() {
            self.paint_timer.cancel();
        } else if draws {
            self.paint_timer.close(life, device, queue);
        }
        applied.or_else(|e| self.unless_lost(e))
    }

    /// The split surfaces whose texture changed size under their slice.
    pub fn split_stale_ids(&self) -> Vec<usize> {
        self.split.stale_ids(&self.surface_images.textures())
    }

    /// The surfaces this window composites split, by id.
    pub fn split_surface_ids(&self) -> Vec<usize> {
        self.split.surface_ids().collect()
    }

    /// Register this paint's `RenderSurface` GPU frames with the Vello
    /// renderer and hand back each one's image, by surface id (#1768); see
    /// `SurfaceImages::sync`.
    pub fn sync_surface_images(
        &mut self,
        frames: impl Iterator<Item = (usize, Texture)>,
    ) -> std::collections::HashMap<usize, vello::peniko::ImageData> {
        self.surface_images.sync(&mut self.renderer, frames)
    }

    /// Hold the app's textures `frames` draws ([`Self::image_holds`]).
    /// Answers the surfaces that show another texture than at the last paint.
    pub(crate) fn hold_images(
        &mut self,
        frames: Vec<(usize, crate::render_surface::TextureSource)>,
    ) -> Vec<usize> {
        let shown = &self.surface_images.by_surface;
        let changed = frames
            .iter()
            .filter(|(id, t)| shown.get(id).is_none_or(|(was, _)| *was != t.texture))
            .map(|(id, _)| *id)
            .collect();
        self.image_holds = frames;
        changed
    }
}

/// The texture a window is presented from, which a debug screenshot reads:
/// the composited texture (layers + UI) while there are layers, else the UI
/// texture.
///
/// The composited texture is made when layers first arrive and outlived them:
/// a screenshot taken after a `GameViewport`'s or named surface's subtree
/// unmounted read it, and showed that subtree's last frame for good, while
/// the window itself was presented from the UI texture and was right (#1799).
#[cfg(any(feature = "debug", test))]
pub(crate) fn presented_texture<'a, T: ?Sized>(
    composited: Option<&'a T>,
    ui: &'a T,
    layers: bool,
) -> &'a T {
    presented_frame(composited, ui, layers).0
}

/// [`presented_texture`] and how its colour carries alpha (#2215): the
/// composited texture holds premultiplied colour, the UI texture Vello's
/// straight colour. What `on_frame_composited` hands over.
pub(crate) fn presented_frame<'a, T: ?Sized>(
    composited: Option<&'a T>,
    ui: &'a T,
    layers: bool,
) -> (&'a T, crate::composited_frame::FrameAlpha) {
    use crate::composited_frame::FrameAlpha;
    match composited {
        Some(c) if layers => (c, FrameAlpha::Premultiplied),
        _ => (ui, FrameAlpha::Straight),
    }
}

/// The colour Vello renders the UI over: transparent under composite layers
/// (CPU-pixel layers and zero-copy GPU texture layers), so they show through
/// the UI's viewport holes, else the window's base.
///
/// It used to look at the CPU layers alone, so a window whose only layer was a
/// GPU texture (a `GpuTextureRegistrar` surface) rendered its UI over opaque
/// white, which covered the layer: the hole showed white unless the window was
/// transparent, whose base is transparent anyway (#1774).
pub(crate) fn ui_base_color(window_base: Color, cpu_layers: bool, gpu_layers: bool) -> Color {
    if cpu_layers || gpu_layers {
        Color::TRANSPARENT
    } else {
        window_base
    }
}

/// The `RenderSurface` GPU frames registered with one Vello renderer, by
/// surface id: the texture and the image it was registered as (#1768).
#[derive(Default)]
pub(crate) struct SurfaceImages {
    pub(super) by_surface: std::collections::HashMap<usize, (Texture, vello::peniko::ImageData)>,
}

impl SurfaceImages {
    /// Each registered surface's texture, by id.
    pub(crate) fn textures(&self) -> std::collections::HashMap<usize, Texture> {
        self.by_surface
            .iter()
            .map(|(id, (texture, _))| (*id, texture.clone()))
            .collect()
    }

    /// Register `frames` with `renderer` and hand back each one's image, by
    /// surface id. A surface keeps its registration while its texture is the
    /// same one; a new texture (a resize) is registered again and the old
    /// one dropped, as is every surface missing from `frames`. The images are
    /// drawn premultiplied, as a compositor layer's pixels were read.
    pub(crate) fn sync(
        &mut self,
        renderer: &mut VelloRenderer,
        frames: impl Iterator<Item = (usize, Texture)>,
    ) -> std::collections::HashMap<usize, vello::peniko::ImageData> {
        let mut now = std::collections::HashMap::new();
        for (id, texture) in frames {
            let image = match self.by_surface.remove(&id) {
                Some((kept, image)) if kept == texture => {
                    // Vello 0.9+ keeps an image resident in its atlas and
                    // copies an override texture again only when told to
                    // (Vello 0.7 copied every one each render). The surface
                    // may have drawn into this texture since the last render,
                    // so mark it (#1955).
                    renderer.mark_override_image_dirty(&image);
                    image
                }
                old => {
                    if let Some((_, image)) = old {
                        renderer.unregister_texture(image);
                    }
                    let mut image = renderer.register_texture(texture.clone());
                    image.alpha_type = vello::peniko::ImageAlphaType::AlphaPremultiplied;
                    image
                }
            };
            now.insert(id, (texture, image));
        }
        // A dropped registration's atlas space is taken by the next render
        // that needs it: the patched `vello_encoding` evicts any image the
        // current render does not draw (#1955, the Vello fork in `Cargo.toml`).
        for (_, (_, image)) in std::mem::replace(&mut self.by_surface, now) {
            renderer.unregister_texture(image);
        }
        self.by_surface
            .iter()
            .map(|(id, (_, image))| (*id, image.clone()))
            .collect()
    }
}

/// The surface's alpha mode (#1523): opaque (`Auto`) unless the window is
/// transparent, then one that blends with what is behind it. `Auto` picks
/// `Opaque` on Vulkan, which painted a transparent window black.
/// `PreMultiplied` is preferred: it is what Vulkan on Wayland and X11 offers
/// (Mesa's WSI never offers `PostMultiplied`), and the composited layers are
/// premultiplied already. Either way [`present_step`] converts Vello's
/// straight alpha to what the mode reads.
pub(crate) fn surface_alpha_mode(
    transparent: bool,
    offered: &[wgpu::CompositeAlphaMode],
) -> wgpu::CompositeAlphaMode {
    use wgpu::CompositeAlphaMode as A;
    if !transparent {
        return A::Auto;
    }
    [A::PreMultiplied, A::PostMultiplied, A::Inherit]
        .into_iter()
        .find(|m| offered.contains(m))
        .unwrap_or(A::Auto)
}

/// How the frame reaches the window surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresentStep {
    /// `copy_texture_to_texture`: same format, same alpha encoding.
    Copy,
    /// A full-surface pass through the compositor.
    Pass(crate::shell::compositor::PresentAlpha),
}

/// Whether a surface in `alpha_mode` reads premultiplied pixels. `Opaque`
/// and `Auto` (an opaque window) ignore alpha, and an opaque frame is the
/// same in either encoding. macOS's `PostMultiplied` is a `CAMetalLayer`
/// with `opaque = false` (wgpu-hal `metal/surface.rs`), whose contents Core
/// Animation composites as premultiplied, so it is read as premultiplied
/// there too (reasoned from the code, not tested on a Mac).
fn surface_reads_premultiplied(alpha_mode: wgpu::CompositeAlphaMode) -> Option<bool> {
    use wgpu::CompositeAlphaMode as A;
    match alpha_mode {
        A::PreMultiplied | A::Inherit => Some(true),
        A::PostMultiplied => Some(cfg!(target_os = "macos")),
        A::Opaque | A::Auto => None,
    }
}

/// The present step for a surface in `alpha_mode`: from the composited
/// layers (`layered`: premultiplied, already in the surface's format) or
/// from Vello's render texture (straight alpha, `Rgba8Unorm`, so a copy
/// needs `rgba_surface`).
pub(crate) fn present_step(
    alpha_mode: wgpu::CompositeAlphaMode,
    layered: bool,
    rgba_surface: bool,
) -> PresentStep {
    use crate::shell::compositor::PresentAlpha as P;
    let premultiplied = surface_reads_premultiplied(alpha_mode);
    match (layered, premultiplied) {
        (true, Some(false)) => PresentStep::Pass(P::Unpremultiply),
        (true, _) => PresentStep::Copy,
        (false, Some(true)) => PresentStep::Pass(P::Premultiply),
        (false, _) if rgba_surface => PresentStep::Copy,
        (false, _) => PresentStep::Pass(P::Straight),
    }
}
