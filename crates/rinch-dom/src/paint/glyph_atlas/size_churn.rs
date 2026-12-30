use super::RunSpec;

/// Which glyph runs are changing size frame after frame (#2301 review): a
/// `font-size` or `scale()` animation, or animated variation coordinates,
/// would make a new set of masks every frame, costing more than outlines. One
/// per painter, whose `reset` starts a frame.
///
/// A run's **family** is its font file; its **size** is the device size, the
/// emboldening, the hinting and the variation coordinates. A size is **new**
/// when the painter has not drawn it in its family in the last
/// [`SIZE_MEMORY_FRAMES`] frames. A size that is new while its family is
/// animating (each of the two frames before drew a new size there too) is drawn
/// as outlines the first `OUTLINE_DRAWS` frames that draw it, and from the
/// atlas after that. Only being new again gives it more, so text whose size has
/// stopped changing is back on the atlas after that many repaints, however far
/// apart they are and whatever else they draw.
///
/// It is not back at once because a slow animation repeats sizes: text is drawn
/// in whole 1/64 px (#3860), which a `font-size` growing by a pixel a second
/// does not always reach by the next frame, and one that turns round passes the
/// sizes it just drew. Outlines and masks look different, so going back and
/// forth between them would flicker. A frame that draws such a size as outlines
/// keeps the animation going, as a new size does.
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
    /// family -> the last frame it drew a new size or an animation's outlines
    /// in, and how many frames running (ending there) did.
    active: rustc_hash::FxHashMap<(u64, u32), (u64, u32)>,
}

/// What [`SizeChurn`] keeps of a size.
#[derive(Clone, Copy)]
struct Seen {
    /// The frame it was last drawn in.
    last: u64,
    /// Whether it was drawn as outlines in `last`.
    outline: bool,
    /// How many more frames may draw it as outlines.
    outlines_left: u8,
}

/// How many frames [`SizeChurn`] remembers a size for.
pub const SIZE_MEMORY_FRAMES: u64 = 8;

/// How many frames draw a size of an animation as outlines. For one size
/// animating alone: it is found by new sizes in three frames running, so it
/// moves at least two steps of 1/64 px in three frames and draws a size in at
/// most two frames running, two on the way out and two on the way back.
///
/// Known limit (#3960): new sizes are counted per font file, so other sizes of
/// the file keep it animating while a slow one holds each step. A size that
/// holds a step for more than 4 frames (under about 0.23 px/s at 60 Hz) then
/// switches between outlines and masks at every step.
const OUTLINE_DRAWS: u8 = 4;

impl SizeChurn {
    /// Start a frame.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        if self.frame.is_multiple_of(SIZE_MEMORY_FRAMES) {
            let horizon = self.frame.saturating_sub(SIZE_MEMORY_FRAMES);
            self.seen.retain(|_, s| s.last >= horizon);
            self.active.retain(|_, (f, _)| *f >= horizon);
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
        // How many frames running, up to the one before this, were active.
        let streak = match self.active.get(&family) {
            // Another size of the family was active in this frame.
            Some(&(last, run)) if last == frame => run - 1,
            Some(&(last, run)) if last + 1 == frame => run,
            _ => 0,
        };
        let known = seen.filter(|s| frame - s.last <= SIZE_MEMORY_FRAMES);
        let outlines_left = match known {
            Some(s) => s.outlines_left,
            // Two first sizes in a row (a page drawn over two partial frames)
            // are not yet an animation.
            None if streak >= 2 => OUTLINE_DRAWS,
            None => 0,
        };
        let outline = outlines_left > 0;
        if known.is_none() || outline {
            self.active.insert(family, (frame, streak + 1));
        }
        self.seen.insert(
            (family, size),
            Seen {
                last: frame,
                outline,
                outlines_left: outlines_left.saturating_sub(1),
            },
        );
        outline
    }
}
