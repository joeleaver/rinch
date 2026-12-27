//! What the renderer hands the presenter: one painted interface frame.

use std::sync::Arc;

use peniko::Color;
use rinch_platform::CompositeLayer;
use wgpu::Texture;

use super::ui_ring::UiSlot;
use crate::render_surface::{Placement, TextureSource};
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
    /// The surfaces whose newest texture is read from their slot at each
    /// composite, in place of the one the frame was painted with.
    pub(crate) surfaces: Vec<SurfacePlace>,
}

/// Where a frame shows a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlacedAt {
    /// In the surface's slice of [`UiFrame::split`].
    Split,
    /// In this one of [`UiFrame::gpu_layers`].
    Layer(usize),
}

/// A surface that a frame shows.
pub(crate) struct SurfacePlace {
    pub(crate) id: usize,
    pub(crate) placement: Placement,
    /// The texture size the frame was painted for. One of another size is
    /// stretched to the same place.
    pub(crate) painted_for: (u32, u32),
    pub(crate) at: PlacedAt,
}

/// The app's textures one composite reads, held until it is submitted.
#[derive(Default)]
pub(super) struct HeldTextures(Vec<(usize, PlacedAt, TextureSource)>);

impl HeldTextures {
    /// The split surfaces' textures, for [`SplitSnapshot::composite`].
    pub(super) fn split(&self) -> LiveTextures {
        self.0
            .iter()
            .filter(|(_, at, _)| *at == PlacedAt::Split)
            .map(|(id, _, t)| (*id, (t.view.clone(), (t.width, t.height))))
            .collect()
    }

    #[cfg(test)]
    pub(super) fn sizes(&self) -> Vec<(u32, u32)> {
        self.0.iter().map(|(.., t)| (t.width, t.height)).collect()
    }

    #[cfg(test)]
    pub(super) fn textures(&self) -> Vec<Texture> {
        self.0.iter().map(|(.., t)| t.texture.clone()).collect()
    }

    fn layer(&self, index: usize) -> Option<&wgpu::TextureView> {
        self.0
            .iter()
            .find(|(_, at, _)| *at == PlacedAt::Layer(index))
            .map(|(.., t)| &t.view)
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
                    let texture = place.placement.slot().hold()?;
                    let same_device = texture.generation == self.generation
                        // Made before any device was published (`made_on_current_device`).
                        || texture.generation == 0;
                    same_device.then_some((place.id, place.at, texture))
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
        let placed = |p: &SurfacePlace| p.at == PlacedAt::Layer(index);
        if self.surfaces.iter().any(placed) {
            held.layer(index)
        } else {
            Some(&self.gpu_layers[index].view)
        }
    }
}

/// A frame can go to another thread, and borrows nothing.
const _: () = {
    const fn sendable<T: Send + 'static>() {}
    sendable::<UiFrame>();
};
