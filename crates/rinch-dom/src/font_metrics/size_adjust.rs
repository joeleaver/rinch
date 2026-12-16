//! `font-size-adjust` in the font metrics `ex`, `ch`, `cap` and `ic` read
//! (#3687).
//!
//! The property scales the first available font so that one of its metrics
//! (the x-height by default, or `cap-height`, `ch-width`, `ic-width`,
//! `ic-height`) is the given fraction of the computed font size, and the
//! font-relative units read that font at the size it gives. `em` keeps the
//! computed size. As Chrome 159 does it, measured on the generated axis face
//! and Inter (`tests/it/text_and_fonts/font_width_size_adjust_3687_tests.rs`
//! has the numbers):
//!
//! - The **aspect** (the metric over the size) is read at the used size
//!   itself, which an `opsz` face's metric depends on under
//!   `font-optical-sizing: auto`. So the used size is a fixed point,
//!   `factor * size / aspect(used)`, found here by iterating from the
//!   computed size; it settles in two or three steps (the metric moves
//!   slowly along `opsz`, and in whole font units, see the module docs one
//!   level up).
//! - The aspect, and the units read under the adjustment, ignore
//!   `font-variation-settings`: at 20px with `"wght" 900` (whose `0` is half
//!   as wide again) `ch-width 0.5` gives the same used size as without, and
//!   `10ch` is `100px`; the weight's synthesis (`font-weight: 900`) does move
//!   both. With `"opsz" 72` the used size of `font-size-adjust: 0.6` is the
//!   `auto` one too.
//! - The used size is **whole 1/64 px, rounded down**: Inter's x-height is
//!   0.545898 em, so `0.6` at 20px is 21.98 and Chrome's is 21.96875 (a run
//!   of a thousand `x`s is 11992.72px, a thousand of Inter's `x` advances at
//!   21.96875px).
//! - A metric the face lacks takes Stylo's `from-font` fallback: `0.5` for
//!   the x-height and `0`, the ascent for the cap height, `1` for the
//!   ideographic advance (the axis face has no `水`: `ic-width 0.9` at 20px
//!   is 18px). `ic-height` reads the vertical advance, which rinch's
//!   provider never answers (it lays out no vertical text), so it is `1`.
//!
//! The metrics of the face at that size are what the provider then scales,
//! so a `width: 10ex` under `font-size-adjust: 0.6` at 20px is `120px`
//! (Chrome: 119.9375).

use style::properties::style_structs::Font as StyloFont;
use style::values::computed::font::FontSizeAdjust;

use super::{EmMetrics, ResolvedFace, scale};

/// The metric a `font-size-adjust` holds to its factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Basis {
    ExHeight(f32),
    CapHeight(f32),
    ChWidth(f32),
    IcWidth(f32),
    IcHeight(f32),
}

impl Basis {
    /// `font`'s `font-size-adjust`; `None` for `none` (or a factor that is not
    /// finite).
    pub(super) fn of(font: &StyloFont) -> Option<Self> {
        let basis = match font.font_size_adjust {
            FontSizeAdjust::None => return None,
            FontSizeAdjust::ExHeight(f) => Self::ExHeight(f.0),
            FontSizeAdjust::CapHeight(f) => Self::CapHeight(f.0),
            FontSizeAdjust::ChWidth(f) => Self::ChWidth(f.0),
            FontSizeAdjust::IcWidth(f) => Self::IcWidth(f.0),
            FontSizeAdjust::IcHeight(f) => Self::IcHeight(f.0),
        };
        basis.factor().is_finite().then_some(basis)
    }

    fn factor(self) -> f32 {
        match self {
            Self::ExHeight(f)
            | Self::CapHeight(f)
            | Self::ChWidth(f)
            | Self::IcWidth(f)
            | Self::IcHeight(f) => f,
        }
    }

    /// The metric over the size, of `m` read at `size` CSS px, with Stylo's
    /// `from-font` fallbacks for a metric the face lacks.
    fn aspect(self, m: &EmMetrics, size: f32, dpr: f32) -> f32 {
        let vertical = matches!(self, Self::IcHeight(_));
        let px = scale(m, size, dpr, vertical);
        let metric = match self {
            Self::ExHeight(_) => px.x_height.map(|l| l.px()),
            Self::CapHeight(_) => Some(px.cap_height.unwrap_or(px.ascent).px()),
            Self::ChWidth(_) => px.zero_advance_measure.map(|l| l.px()),
            Self::IcWidth(_) | Self::IcHeight(_) => px.ic_width.map(|l| l.px()),
        };
        let fallback = match self {
            Self::ExHeight(_) | Self::CapHeight(_) | Self::ChWidth(_) => 0.5,
            Self::IcWidth(_) | Self::IcHeight(_) => 1.0,
        };
        metric.map_or(fallback, |metric| metric / size)
    }
}

/// Steps the fixed point is looked for in. It settles in two or three; one
/// that keeps moving (an aspect that jumps back and forth across a rounding
/// of the used size) takes the last.
const STEPS: usize = 8;

/// The face's metrics under `adjust`, and the used size they apply at, for
/// `font` at `size` CSS px (module docs).
pub(super) fn used_metrics(
    face: &ResolvedFace,
    font: &StyloFont,
    size: f32,
    dpr: f32,
    adjust: Basis,
) -> (EmMetrics, f32) {
    let factor = adjust.factor();
    let mut used = size;
    let mut m = face.metrics_located(font, used, false);
    for _ in 0..STEPS {
        let aspect = adjust.aspect(&m, used, dpr);
        let next = whole_64ths(factor * size / aspect);
        if !(next.is_finite() && next >= 0.0) || next == used {
            break;
        }
        used = next;
        m = face.metrics_located(font, used, false);
    }
    (m, used)
}

/// `px` rounded down to whole 1/64 px, as Chrome's used size is.
fn whole_64ths(px: f32) -> f32 {
    (px * 64.0).floor() / 64.0
}
