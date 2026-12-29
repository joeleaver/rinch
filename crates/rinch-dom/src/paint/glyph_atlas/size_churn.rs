use super::RunSpec;

/// Which glyph runs are changing size frame after frame (#2301 review): a
/// `font-size` or `scale()` animation, or animated variation coordinates,
/// would make a new set of masks every frame, costing more than outlines. One
/// per painter, whose `reset` starts a frame.
///
/// A run's **family** is its font file; its **size** is the device size, the
/// emboldening, the hinting and the variation coordinates. A size is **new**
/// when the painter has not drawn it in its family in the last
/// [`SIZE_MEMORY_FRAMES`] frames. A new size in a family that also drew new
/// sizes in the two frames before is animating, and is drawn as outlines. When
/// the size has not changed for [`ANIMATION_GAP_FRAMES`] frames it goes back to
/// the atlas.
///
/// A slow animation repeats a size for a frame or two: text is drawn in whole
/// 1/64 px (#3860), which a `font-size` growing by a pixel a second does not
/// always reach by the next frame, and one that turns round passes the sizes it
/// just drew. Neither ends the animation, as outlines and masks look different
/// and going back and forth between them would flicker.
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
    /// By `(family, size)`.
    seen: rustc_hash::FxHashMap<((u64, u32), u64), Seen>,
    /// family -> the last frame its size changed in, and how many changes ran
    /// on from each other, ending there.
    last_new: rustc_hash::FxHashMap<(u64, u32), (u64, u32)>,
}

/// What [`SizeChurn`] keeps of a size.
#[derive(Clone, Copy)]
struct Seen {
    /// The frame it was last drawn in.
    last: u64,
    /// The frame the text changed to it in.
    since: u64,
    /// Whether it was drawn as outlines in `last`.
    outline: bool,
}

/// How many frames [`SizeChurn`] remembers a size for.
pub const SIZE_MEMORY_FRAMES: u64 = 8;

/// The most frames from one size of an animation to its next: one held for as
/// long has settled. An animation is found by new sizes in three frames
/// running, which one so slow never has.
pub const ANIMATION_GAP_FRAMES: u64 = 3;

impl SizeChurn {
    /// Start a frame.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        if self.frame.is_multiple_of(SIZE_MEMORY_FRAMES) {
            let horizon = self.frame.saturating_sub(SIZE_MEMORY_FRAMES);
            self.seen.retain(|_, s| s.last >= horizon);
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
        let seen = self.seen.get(&(family, size)).copied();
        if let Some(s) = seen
            && s.last == frame
        {
            return s.outline;
        }
        // A size of the animation it comes back to, having drawn another in
        // between, is a change too.
        let changed = seen.is_none_or(|s| {
            frame - s.last > SIZE_MEMORY_FRAMES || (s.outline && s.last + 1 < frame)
        });
        let (since, outline) = match seen {
            Some(s) if !changed => (s.since, s.outline && frame - s.since < ANIMATION_GAP_FRAMES),
            _ => {
                // Animating: a change now, and one in each of the two frames
                // before; from then on, one every few frames. Two first sizes
                // in a row (a page drawn over two partial frames) are not yet
                // an animation.
                let run = match self.last_new.get(&family) {
                    // Another run of the family changed in this frame.
                    Some(&(last, run)) if last == frame => run - 1,
                    Some(&(last, run)) if last + 1 == frame => run,
                    Some(&(last, run)) if run >= 3 && frame - last <= ANIMATION_GAP_FRAMES => run,
                    _ => 0,
                };
                self.last_new.insert(family, (frame, run + 1));
                (frame, run >= 2)
            }
        };
        self.seen.insert(
            (family, size),
            Seen {
                last: frame,
                since,
                outline,
            },
        );
        outline
    }
}
