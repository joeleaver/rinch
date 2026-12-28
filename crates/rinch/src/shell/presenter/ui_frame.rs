//! What the renderer hands the presenter: one painted interface frame.

use std::sync::Arc;

use peniko::Color;
use rinch_platform::CompositeLayer;
use wgpu::Texture;

use super::ui_ring::UiSlot;
use super::uploads::Uploads;
use crate::render_surface::{InSceneReason, PlaceSource, SurfaceShared, TextureSource};
use crate::shell::desktop::GpuTextureLayer;
use crate::shell::split_frame::{LiveTextures, SplitSnapshot};

/// A painted interface frame, all that compositing it reads: handles and
/// shared data, no borrow of the renderer. It is `Send`: a presenter thread
/// (#3894) keeps it, and composites it again with each new texture of the
/// surfaces it places.
///
/// Presented in line, it holds the renderer's own UI texture, not a copy, and
/// places no surface: the renderer paints its next frame into the same
/// texture and holds the app's textures itself, so a frame is presented
/// before that starts.
pub(crate) struct UiFrame {
    /// The UI, as Vello rendered it (`Rgba8Unorm`, straight alpha). Its size
    /// is the frame's: the window's when it was painted.
    pub(crate) ui: Texture,
    /// The window's colour under the first layer.
    pub(crate) base_color: Color,
    /// CPU-pixel layers under the UI, in paint order.
    pub(crate) layers: Arc<Vec<CompositeLayer>>,
    /// Texture layers under the UI, over [`Self::layers`].
    pub(crate) gpu_layers: Arc<Vec<GpuTextureLayer>>,
    /// The surfaces composited split (#1865) with their slices and textures;
    /// `None` when nothing is split.
    pub(crate) split: Option<SplitSnapshot>,
    /// Counts a window's frames, from 1; 0 for one presented in line.
    pub(crate) serial: u64,
    /// The [generation](crate::shell::desktop::gpu_generation) of the device
    /// everything here is on: a texture of another is not composited.
    pub(crate) generation: u64,
    /// Keeps [`Self::ui`] from being written while the frame is there.
    pub(crate) slot: Option<UiSlot>,
    /// The surfaces whose newest texture, or CPU frame, is read at each
    /// composite, in place of the one the frame was painted with.
    pub(crate) surfaces: Vec<SurfacePlace>,
    /// The surfaces this frame shows whose next frame takes a paint, and why.
    pub(crate) in_scene: Vec<(usize, InSceneReason)>,
}

/// Where a frame shows a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlacedAt {
    /// In the surface's slice of [`UiFrame::split`].
    Split,
    /// In this one of [`UiFrame::gpu_layers`].
    Layer(usize),
    /// In this one of [`UiFrame::layers`], which has no pixels of its own.
    PixelLayer(usize),
}

/// A surface that a frame shows.
pub(crate) struct SurfacePlace {
    pub(crate) id: usize,
    pub(crate) source: PlaceSource,
    /// The size of the texture or CPU frame it was painted for. One of another size is
    /// stretched to the same place.
    pub(crate) painted_for: (u32, u32),
    pub(crate) at: PlacedAt,
    /// Whether any of its place is in the window.
    pub(crate) seen: bool,
    pub(crate) shared: Arc<SurfaceShared>,
}

/// The textures of the placed surfaces one composite reads; the app's are
/// held until it is submitted.
#[derive(Default)]
pub(super) struct HeldTextures(Vec<Held>);

struct Held {
    id: usize,
    at: PlacedAt,
    view: wgpu::TextureView,
    size: (u32, u32),
    /// The app's, for a surface that gives textures.
    _texture: Option<TextureSource>,
}

impl HeldTextures {
    /// The split surfaces' textures, for [`SplitSnapshot::composite`].
    pub(super) fn split(&self) -> LiveTextures {
        self.0
            .iter()
            .filter(|h| h.at == PlacedAt::Split)
            .map(|h| (h.id, (h.view.clone(), h.size)))
            .collect()
    }

    #[cfg(test)]
    pub(super) fn sizes(&self) -> Vec<(u32, u32)> {
        self.0.iter().map(|h| h.size).collect()
    }

    #[cfg(test)]
    pub(super) fn textures(&self) -> Vec<Texture> {
        self.0
            .iter()
            .filter_map(|h| Some(h._texture.as_ref()?.texture.clone()))
            .collect()
    }

    /// Add the CPU frames `frame` places, as `uploads` has them.
    pub(super) fn add_uploads(&mut self, frame: &UiFrame, uploads: &Uploads) {
        for place in &frame.surfaces {
            if matches!(place.source, PlaceSource::Pixels(_))
                && let Some((view, size)) = uploads.get(place.id)
            {
                self.0.push(Held {
                    id: place.id,
                    at: place.at,
                    view,
                    size,
                    _texture: None,
                });
            }
        }
    }

    fn view_at(&self, at: PlacedAt) -> Option<&wgpu::TextureView> {
        self.0.iter().find(|h| h.at == at).map(|h| &h.view)
    }
}

impl UiFrame {
    /// Whether layers go under the UI.
    pub(crate) fn layered(&self) -> bool {
        !self.layers.is_empty() || !self.gpu_layers.is_empty()
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.ui.width(), self.ui.height())
    }

    /// Take the newest texture of every surface placed here.
    pub(super) fn hold_textures(&self) -> HeldTextures {
        HeldTextures(
            self.surfaces
                .iter()
                .filter_map(|place| {
                    let texture = place.source.slot()?.hold()?;
                    let same_device = texture.generation == self.generation
                        // Made before any device was published (`made_on_current_device`).
                        || texture.generation == 0;
                    same_device.then(|| Held {
                        id: place.id,
                        at: place.at,
                        view: texture.view.clone(),
                        size: (texture.width, texture.height),
                        _texture: Some(texture),
                    })
                })
                .collect(),
        )
    }

    /// The view texture layer `index` shows: the newest one in `held`, or for
    /// a surface not placed here its own. `None` when the surface has none now.
    pub(super) fn layer_view<'a>(
        &'a self,
        index: usize,
        held: &'a HeldTextures,
    ) -> Option<&'a wgpu::TextureView> {
        let at = PlacedAt::Layer(index);
        if self.surfaces.iter().any(|p| p.at == at) {
            held.view_at(at)
        } else {
            Some(&self.gpu_layers[index].view)
        }
    }

    /// The view CPU layer `index` shows when a surface is placed there:
    /// `Some(None)` when that has no frame. `None` for a layer that has its
    /// own pixels.
    pub(super) fn pixel_layer_view<'a>(
        &self,
        index: usize,
        held: &'a HeldTextures,
    ) -> Option<Option<&'a wgpu::TextureView>> {
        let at = PlacedAt::PixelLayer(index);
        self.surfaces
            .iter()
            .any(|p| p.at == at)
            .then(|| held.view_at(at))
    }
}

/// A frame can go to another thread, and borrows nothing.
const _: () = {
    const fn sendable<T: Send + 'static>() {}
    sendable::<UiFrame>();
};
