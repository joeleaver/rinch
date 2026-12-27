//! A window's finished picture on the GPU, given to another thread.

use std::sync::Arc;

use wgpu::Texture;

use super::ui_ring::UiSlot;
use crate::composited_frame::FrameAlpha;

/// What keeps a [`Picture`]'s texture from being written again.
#[expect(dead_code, reason = "held, never read")]
pub(super) enum Lease {
    /// An interface frame's own texture.
    Ui(Option<UiSlot>),
    /// One of the presenter's copies for `on_frame_composited`.
    Copy(Arc<Texture>),
    /// The presenter draws its next frame into it: a reader gets that one
    /// whole, or this one, whichever was submitted last.
    None,
}

/// A window's picture: the texture, and how its colour carries alpha.
pub(crate) struct Picture {
    pub(crate) texture: Texture,
    pub(crate) alpha: FrameAlpha,
    pub(super) _lease: Lease,
}
