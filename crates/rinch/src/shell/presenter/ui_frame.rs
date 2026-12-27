//! What the renderer hands the presenter: one painted interface frame.

use std::sync::Arc;

use peniko::Color;
use rinch_platform::CompositeLayer;
use wgpu::Texture;

use crate::shell::desktop::GpuTextureLayer;
use crate::shell::split_frame::SplitSnapshot;

/// A painted interface frame, all that compositing it reads: handles and
/// shared data, no borrow of the renderer. It is `Send`, so that a presenter
/// can come to run on a thread of its own (#3894, stage P3 of
/// `docs/design/interface-threads.md`).
///
/// Presented in line, it holds the renderer's own UI texture, not a copy: the
/// renderer paints its next frame into the same texture, so a frame is
/// presented before that starts.
pub(crate) struct UiFrame {
    /// The UI, as Vello rendered it (`Rgba8Unorm`, straight alpha), the size
    /// of the window's surface.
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
}

impl UiFrame {
    /// Whether layers go under the UI.
    pub(crate) fn layered(&self) -> bool {
        !self.layers.is_empty() || !self.gpu_layers.is_empty()
    }
}

/// A frame can go to another thread, and borrows nothing.
const _: () = {
    const fn sendable<T: Send + 'static>() {}
    sendable::<UiFrame>();
};
