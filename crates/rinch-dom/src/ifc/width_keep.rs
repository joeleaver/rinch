//! When a paint layout broken at one width is still the layout another width
//! would break (`WidthKeep`, #3243).
//!
//! Since #3202 an IFC root's paint layout is broken at the box's unrounded
//! content width, the width its measure broke it at, and aligned within the
//! rounded one. The unrounded width moves by a fraction of a pixel far more
//! often than the box does: an edit in one cell of an auto-layout table
//! shares the table's spare width between its columns again, and every cell
//! moves. `build_ifc_layouts` used to build a root again whenever either
//! width moved by 0.01px, which made such an edit shape every cell
//! (`dom::table_cell_edit.rows_200` +29%).
//!
//! A layout built at `(w, a)` — broken at `w`, aligned within `a` — is kept at
//! `(w2, a2)` when building it there would give the same lines in the same
//! places. [`WidthKeep`], taken when the layout is built, holds what that
//! question needs, so asking it costs a few compares and no glyph (an evicted
//! layout is asked the same way). The widths may move by any amount; a
//! paragraph qualifies in one of two shapes:
//!
//! - **Wrapping text that did not wrap**, start-aligned left to right: every
//!   line ends at a forced break or the end of the text, and the widest, as
//!   a measure counts it ([`crate::node::measured_width_of`], the same width
//!   that sizes a shrink-to-fit box to hold its text on these lines), fits
//!   both widths with [`MARGIN`] to spare. Breaking at either width then takes
//!   no soft wrap, so the lines are the same; each line is placed at its
//!   start (parley aligns a line within its line box only for `right`,
//!   `center`, `end`, or in a right-to-left paragraph, none of which
//!   qualifies, and `justify` stretches no line that ends at a forced break).
//!   The one thing that does follow `w` is each line box's right end
//!   (`inline_max_coord`), past the text: it is read only as a bound on where
//!   the lines can draw or be hit (paint's cull and ink reach, the hit-test
//!   prune), and no glyph or hit is ever there.
//! - **Text that may not wrap** (`nowrap`, `pre`): broken unconstrained, so
//!   the lines never depend on `w`. Their placement does, through the
//!   alignment width ([`super::line_break::aligned_within`]): a line aligned
//!   away from the start is aligned within `a`, or within the paragraph's own
//!   width when `w` is that width, and that answer must come out the same.
//!
//! Both also need the glyph-overflow answer (`InlineLayout::glyph_overflow`,
//! against the room `min(w, a)`) to be the same. A layout beside floats, with
//! a percentage `text-indent` (resolved against `a`), cut by `text-overflow:
//! ellipsis` (cut at `w`) or clamped by `line-clamp` takes none: those all
//! read the widths in ways this does not model, and are rebuilt as before.
//!
//! The kept layout keeps the widths it was built at (`InlineLayout::max_width`
//! and `align_width`), so evicting and restoring it (`text_residency`) builds
//! exactly those lines again, and a later width is asked against them.

use super::*;

/// How far inside a width the widest line must end to be kept there. parley
/// breaks a line when its advance, summed cluster by cluster, passes the
/// width; [`crate::node::measured_width_of`] reads the lines' metrics, which
/// can differ from that sum in the last bits. A line this close to the edge
/// is built again, which is always right.
const MARGIN: f32 = 0.01;

/// What a paint layout needs, besides the widths, to say whether it is still
/// the layout another width would build ([module docs](self)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WidthKeep {
    /// The paragraph's own width: its widest line as a measure counts it.
    own: f32,
    shape: KeepShape,
    /// Where the lines' glyphs reach, unfiltered
    /// ([`InlineLayout::glyph_reach_of`]), and the lines' height: the inputs
    /// of the glyph-overflow answer.
    reach: Option<[f32; 4]>,
    height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum KeepShape {
    /// Wrapping text with no soft wrap, start-aligned left to right.
    Unwrapped,
    /// Text that may not wrap. `aligned_away`: its lines are aligned within
    /// an alignment width ([`super::line_break::aligned_within`]) whenever
    /// one is positive; otherwise they are not aligned within anything.
    NoWrap { aligned_away: bool },
}

/// How a paint layout was built, for [`WidthKeep::of`].
pub(crate) struct KeepInputs<'a> {
    /// Some of the text may wrap: the paragraph was broken at the width.
    pub wraps: bool,
    /// Its lines are aligned away from the left edge (`build_inline_layout`'s
    /// `aligned_away`: `right`, `center`, `end`, or not left to right).
    pub aligned_away: bool,
    pub preserves_spaces: bool,
    pub break_spaces: &'a [std::ops::Range<usize>],
    /// The lines were broken beside floats, or the indent is a percentage.
    pub excluded: bool,
    pub max_width: f32,
    pub align_width: f32,
}

impl WidthKeep {
    /// The keep of a paint layout just built from `inputs`, or `None` for one
    /// that is built again whenever a width moves.
    pub(crate) fn of(
        layout: &parley::Layout<Brush>,
        text: &str,
        inputs: KeepInputs<'_>,
    ) -> Option<Self> {
        use parley::layout::BreakReason;
        if inputs.excluded || !inputs.max_width.is_finite() || !inputs.align_width.is_finite() {
            return None;
        }
        let shape = if inputs.wraps {
            let soft = layout.lines().any(|l| {
                matches!(
                    l.break_reason(),
                    BreakReason::Regular | BreakReason::Emergency
                )
            });
            if soft || inputs.aligned_away {
                return None;
            }
            KeepShape::Unwrapped
        } else {
            KeepShape::NoWrap {
                aligned_away: inputs.aligned_away,
            }
        };
        let own = crate::node::measured_width_of(
            layout,
            text,
            inputs.preserves_spaces,
            f32::INFINITY,
            inputs.break_spaces,
        );
        if shape == KeepShape::Unwrapped && own > inputs.max_width - MARGIN {
            return None;
        }
        Some(Self {
            own,
            shape,
            reach: InlineLayout::glyph_reach_of(layout),
            height: layout.height(),
        })
    }

    /// Whether the layout built at `(w, a)` is the one `(w2, a2)` builds.
    pub(crate) fn holds(&self, (w, a): (f32, f32), (w2, a2): (f32, f32)) -> bool {
        if !w2.is_finite() || !a2.is_finite() {
            return false;
        }
        let placed_same = match self.shape {
            KeepShape::Unwrapped => self.own <= w2 - MARGIN,
            KeepShape::NoWrap { aligned_away } => {
                // `build_inline_layout` hands an alignment width on only for
                // lines aligned away, and `break_lines_hanging_spaces` uses
                // it only when it is positive.
                let aligned = |a: f32| aligned_away && a > 0.0;
                match (aligned(a), aligned(a2)) {
                    (false, false) => true,
                    (true, true) => {
                        let old = aligned_within(self.own, AlignWidth { width: a, up_to: w });
                        let new = aligned_within(
                            self.own,
                            AlignWidth {
                                width: a2,
                                up_to: w2,
                            },
                        );
                        old == new || (old - new).abs() < 0.01
                    }
                    _ => false,
                }
            }
        };
        placed_same && self.overflows(w, a) == self.overflows(w2, a2)
    }

    /// The glyph-overflow answer at `(w, a)`: whether
    /// [`InlineLayout::glyph_overflow_of`] would hold a reach.
    fn overflows(&self, w: f32, a: f32) -> bool {
        InlineLayout::glyph_overflow_within(self.reach, w.min(a), self.height).is_some()
    }
}
