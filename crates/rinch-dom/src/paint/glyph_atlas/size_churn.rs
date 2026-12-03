use super::RunSpec;

/// Which glyph runs are changing size frame after frame (#2301 review): a
/// `font-size` or `scale()` animation, or animated variation coordinates,
/// would make a new set of masks every frame, costing more than outlines. One
/// per painter, whose `reset` starts a frame.
///
/// A run's **family** is its font file; its **size** is the device size, the
/// emboldening, the hinting and the variation coordinates. A size is **new**
/// when the painter has not drawn it in its family in the last
/// [`SIZE_MEMORY_FRAMES`] frames. A new size in a family that also drew a new
/// size in the previous frame is animating, and is drawn as outlines. When the
/// size stops changing it is no longer new, and goes back to the atlas.
///
/// Remembering sizes for several frames, not one, matters for partial frames,
/// which draw only their damage: a caret line and a clock in one face
/// repainted on alternate frames are both "seen recently", and a size that
/// comes back after a frame away (A, B, A) is not new either. A still page
/// draws no new size after its first frame, and a translation changes no
/// size, so neither ever falls back.
#[derive(Default)]
pub struct SizeChurn {
    frame: u64,
    /// `(family, size)` -> the frame it was last drawn in, and the decision
    /// made for it then.
    seen: rustc_hash::FxHashMap<((u64, u32), u64), (u64, bool)>,
    /// family -> the last frame it drew a new size in, and how many frames
    /// running (ending there) did.
    last_new: rustc_hash::FxHashMap<(u64, u32), (u64, u32)>,
}

/// How many frames [`SizeChurn`] remembers a size for.
pub const SIZE_MEMORY_FRAMES: u64 = 8;

impl SizeChurn {
    /// Start a frame.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        if self.frame.is_multiple_of(SIZE_MEMORY_FRAMES) {
            let horizon = self.frame.saturating_sub(SIZE_MEMORY_FRAMES);
            self.seen.retain(|_, (f, _)| *f >= horizon);
            self.last_new.retain(|_, (f, _)| *f >= horizon);
        }
    }

    /// Whether the run `spec` is animating its size, and should be drawn as
    /// outlines this frame. Records the run's size either way.
    pub fn animating(&mut self, spec: &RunSpec<'_>) -> bool {
        use std::hash::{Hash, Hasher};
        let family = (spec.font.data.id(), spec.font.index);
        let mut h = rustc_hash::FxHasher::default();
        spec.size.to_bits().hash(&mut h);
        spec.embolden.to_bits().hash(&mut h);
        spec.synthetic_bold.to_bits().hash(&mut h);
        spec.skew.to_bits().hash(&mut h);
        spec.hint.hash(&mut h);
        spec.coords.hash(&mut h);
        let size = h.finish();
        let frame = self.frame;
        let slot = self.seen.entry((family, size));
        let last = match &slot {
            std::collections::hash_map::Entry::Occupied(o) => Some(*o.get()),
            std::collections::hash_map::Entry::Vacant(_) => None,
        };
        if let Some((f, outline)) = last
            && f == frame
        {
            return outline;
        }
        let new = last.is_none_or(|(f, _)| frame - f > SIZE_MEMORY_FRAMES);
        // Animating: new now, and new sizes in each of the two frames before.
        // Two first sizes in a row (a page drawn over two partial frames)
        // are not yet an animation.
        let streak = match self.last_new.get(&family) {
            Some(&(f, n)) if f + 1 == frame => n,
            _ => 0,
        };
        let outline = new && streak >= 2;
        match slot {
            std::collections::hash_map::Entry::Occupied(mut o) => {
                *o.get_mut() = (frame, outline);
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert((frame, outline));
            }
        }
        if new {
            let e = self.last_new.entry(family).or_insert((frame, 0));
            *e = match *e {
                (f, n) if f == frame => (f, n),
                (f, n) if f + 1 == frame => (frame, n + 1),
                _ => (frame, 1),
            };
        }
        outline
    }
}
