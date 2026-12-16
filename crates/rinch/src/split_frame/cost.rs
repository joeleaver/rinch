//! What split surfaces cost in GPU memory, and the cap on it (#1865 D6).

use rinch_dom::paint::slicing::{SliceCoverage, SurfaceSlice};

#[cfg(doc)]
use super::SplitFrame;

/// The scratch target slices are rendered into grows in steps of this, as
/// the partial-frame target does (`desktop::partial_frame::PARTIAL_TARGET_STEP`).
const SCRATCH_STEP: u32 = 128;

/// The window's split memory may be this many times its own texture bytes
/// (`width * height * 4`) (#1865 D6). Counted: what splitting adds over
/// drawing in the scene, the scratch target and every kept slice's rendered
/// textures (above slices and coverage masks). Not counted: the window's own
/// textures, a `RenderSurface`'s texture (the app's), and the CPU frames
/// uploaded for split video ([`COUNT_UPLOADS`]).
pub const SPLIT_MEMORY_CAP_WINDOWS: u64 = 4;

/// Whether the uploaded video frames count against the cap. They do not
/// (D6, second amendment, Joe 2026-10-25): in the scene the same frame sits
/// in Vello's image atlas, so splitting a video adds no memory for it. They
/// are still allocated, and freed, by [`SplitFrame::upload_split_frames`].
pub const COUNT_UPLOADS: bool = false;

/// What one split surface holds in GPU memory, as [`split_bytes`] counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SliceCost {
    pub surface_id: usize,
    /// R, `(x, y, width, height)`.
    pub region: (u32, u32, u32, u32),
    /// The R-sized textures rendered and kept for it: each coverage mask
    /// and each above slice.
    pub textures: u32,
    /// The bytes of its uploaded CPU frame (video), or 0.
    pub upload: u64,
}

impl SliceCost {
    pub fn of(s: &SurfaceSlice) -> Self {
        let mask = |c: &SliceCoverage| u32::from(matches!(c, SliceCoverage::Mask(_)));
        Self {
            surface_id: s.surface_id,
            region: s.region,
            textures: mask(&s.own)
                + mask(&s.ancestors)
                + s.base.as_ref().map_or(0, |b| mask(&b.clear))
                + u32::from(s.above_in.is_some())
                + u32::from(s.above_out.is_some()),
            // A CPU frame is uploaded at its own size (`upload_split_frames`);
            // a registered GPU frame is the app's texture.
            upload: if COUNT_UPLOADS && s.straight_alpha {
                u64::from(s.extents.0) * u64::from(s.extents.1) * 4
            } else {
                0
            },
        }
    }

    fn rendered(&self) -> bool {
        self.textures > 0 && self.region.2 > 0 && self.region.3 > 0
    }
}

pub(super) fn scratch_step(v: u32) -> u32 {
    v.div_ceil(SCRATCH_STEP).max(1) * SCRATCH_STEP
}

/// The scratch target `costs` need, `(width, height)`: reaching the far
/// corner of every R rendered into it, in [`SCRATCH_STEP`]s; `(0, 0)` when
/// nothing is rendered.
pub(super) fn scratch_size<'a>(costs: impl IntoIterator<Item = &'a SliceCost>) -> (u32, u32) {
    costs
        .into_iter()
        .filter(|c| c.rendered())
        .fold((0, 0), |(w, h), c| {
            let (x, y, cw, ch) = c.region;
            (w.max(scratch_step(x + cw)), h.max(scratch_step(y + ch)))
        })
}

/// The GPU memory `costs` hold together (#1865 D6): each slice's textures
/// and upload, and the one scratch target they share.
pub fn split_bytes<'a>(costs: impl IntoIterator<Item = &'a SliceCost> + Clone) -> u64 {
    let (sw, sh) = scratch_size(costs.clone());
    let slices: u64 = costs
        .into_iter()
        .map(|c| {
            u64::from(c.region.2) * u64::from(c.region.3) * 4 * u64::from(c.textures) + c.upload
        })
        .sum();
    slices + u64::from(sw) * u64::from(sh) * 4
}

/// The cap for a window of `size` device pixels.
pub fn split_memory_cap(size: (u32, u32)) -> u64 {
    #[cfg(test)]
    if let Some(cap) = CAP_OVERRIDE.with(|c| c.get()) {
        return cap;
    }
    SPLIT_MEMORY_CAP_WINDOWS * u64::from(size.0) * u64::from(size.1) * 4
}

#[cfg(test)]
thread_local! {
    /// A cap the GPU oracles set, so a 400x300 window's slices can pass it.
    pub(crate) static CAP_OVERRIDE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Whether refusals made under the cap for `old` window size are tried
/// again at `new`: only if the cap grew. A resize storm that shrinks or
/// keeps the window keeps them, rather than painting each frame twice to
/// refuse the same surfaces again (#1911 review).
pub fn cap_grew(old: (u32, u32), new: (u32, u32)) -> bool {
    split_memory_cap(new) > split_memory_cap(old)
}

/// Which of `new` (this frame's slices, in paint order) do not fit the cap
/// beside `kept` (the slices kept from earlier frames that this frame did not
/// replace): the first that would pass it, and every one after it (D6: split
/// in paint order until the next one does not fit).
pub fn over_cap(kept: &[SliceCost], new: &[SliceCost], cap: u64) -> Vec<usize> {
    let mut held: Vec<SliceCost> = kept.to_vec();
    for (i, c) in new.iter().enumerate() {
        held.push(*c);
        if split_bytes(&held) > cap {
            return new[i..].iter().map(|c| c.surface_id).collect();
        }
    }
    Vec::new()
}
