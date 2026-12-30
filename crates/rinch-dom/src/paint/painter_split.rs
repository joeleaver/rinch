//! Split surfaces (#1865): what paint offers a [`Painter`](super::Painter)
//! about a GPU surface's frame, and what the painter answers.

use peniko::kurbo::{Affine, Rect};

use super::PaintShape;

/// A GPU surface's frame at its place in paint order, offered to the painter
/// to draw outside the scene (`docs/design/split-layer-gpu-surfaces.md`). All
/// geometry is in device pixels, as paint draws it.
#[derive(Clone, Debug)]
pub struct SurfaceSplit {
    /// The surface's id (`data-render-surface`).
    pub surface_id: usize,
    /// The element's content box, before `node_transform`.
    pub content: Rect,
    /// The element's transform.
    pub node_transform: Affine,
    /// The element's own inner-radius clip, when its corners are rounded.
    pub inner: Option<PaintShape>,
    /// Whether the frame is clipped to `content` (`object-fit` overflowing).
    pub clip_to_content: bool,
    /// The image-to-device transform the in-scene draw would use
    /// (`fit_image`), and the image's size in texels.
    pub image_transform: Affine,
    pub extents: (u32, u32),
    /// Whether the frame's texels are straight alpha (a CPU frame, drawn as
    /// `draw_image` draws one) rather than premultiplied (a registered GPU
    /// texture, #1768).
    pub straight_alpha: bool,
    /// The element's ink in device pixels (its border box grown by its
    /// shadows and outline, transformed): where the paint cull reaches it,
    /// so where damage makes the frame paint it, and split it, again.
    pub ink: Rect,
    /// Set for a `GameViewport`, the **base** layer (#1866): inside `clear`
    /// the game replaces what was painted before it, instead of going over
    /// it (`docs/design/split-layer-gpu-surfaces.md`, *How `GameViewport`
    /// fits on the split path*). `None` for a surface or a video.
    pub base: Option<BaseSplit>,
}

/// What makes a [`SurfaceSplit`] a base layer (#1866).
#[derive(Clone, Debug)]
pub struct BaseSplit {
    /// The viewport's box under its own `border-radius`, in the element's
    /// space (drawn with `node_transform`): where nothing painted beneath it
    /// shows. The image (`image_transform`, `extents`) may cover less of it,
    /// letterboxed.
    pub clear: PaintShape,
    /// Opaque black under the frame inside `clear`, so a letterbox is black
    /// (#354): a CPU frame's. A GPU texture is stretched over the box.
    pub black_backdrop: bool,
}

/// What a painter did with a [`SurfaceSplit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitVerdict {
    /// The painter took the frame out of its scene: the compositor draws it.
    Split,
    /// The caller draws the frame in the scene, as it would have anyway.
    InScene(Refusal),
}

/// A surface a painter left in its scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RefusedSplit {
    pub surface_id: usize,
    /// [`SurfaceSplit::ink`]: damage that covers it paints the surface again.
    pub ink: Rect,
    pub why: Refusal,
}

/// Why a surface stays in the scene (#1865, *Fallback to in-scene*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// This painter, or this frame, does not split (software, embed, or a
    /// frame the runtime did not open for slicing).
    Unsupported,
    /// A group effect is open around the surface: opacity below 1, a blend
    /// other than normal, a mask or another isolated layer (D3a).
    GroupEffect,
    /// The element's or the image's transform rotates or skews (D4a).
    Transform,
    /// Its region overlaps an earlier split surface's (D7a).
    Overlap,
    /// The window's split memory would pass its cap with this surface (D6):
    /// the runtime names the surfaces that do not fit
    /// ([`super::super::vello_painter::VelloPainter::refuse_split`]).
    MemoryCap,
    /// Nothing refuses it: the frame draws every surface in its scene and
    /// only asks ([`super::super::vello_painter::VelloPainter::begin_probe`]).
    Probed,
}
