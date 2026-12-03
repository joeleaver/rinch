//! The sizes cached per inline formatting context root between layouts
//! ([`IfcRootMeasures`], [`IfcMeasure`]) and the baselines of each line.

/// One IFC root's entry in [`IfcState::ifc_measure_cache`](crate::IfcState::ifc_measure_cache).
///
/// A root's measure is built (`RinchDocument::build_inline_layout`) from its
/// members — which nodes, in what order, their text, their `display` and
/// `position`, the size of each atomic inline among them — from every
/// member's typography, and from the available width. The width is the key of
/// each size; typography is covered by the cascade's per-node comparison,
/// which drops the sizes of the root a restyled member belongs to; and the
/// rest is `signature`, a hash of the root's content that the structural pass
/// recomputes and compares.
#[derive(Debug, Default, Clone)]
pub struct IfcRootMeasures {
    /// The content signature this root had when the structural pass last
    /// looked at it, or `None` if it has not seen it since the entry was
    /// created. See `RinchDocument::refresh_ifc_signatures`.
    pub signature: Option<u64>,
    /// `signature` no longer describes what `sizes` were measured from: an
    /// atomic inline in the root changed size outside a structural pass, and
    /// the root was measured again against the new size while `signature`
    /// still records the old one. The next structural pass treats the root as
    /// changed whatever it computes, or a chip that goes back to its earlier
    /// size makes the signature match again and the sizes measured at the
    /// size in between are served (review of #1627).
    pub stale: bool,
    /// `(available-width bits, measure)`, one per available space the
    /// measure function was asked about, newest last, at most
    /// [`IfcRootMeasures::MAX_SIZES`].
    pub sizes: Vec<(u32, IfcMeasure)>,
}

/// One measure's line baselines, `(content width, content height, first,
/// last)`, the baselines from the content-box top
/// ([`AtomicInlineCaches::atomic_line_baselines`](crate::AtomicInlineCaches::atomic_line_baselines), #663).
pub(crate) type LineBaselines = (f32, f32, Option<f32>, Option<f32>);

/// What an IFC root's measure answered under one available width: the content
/// size Taffy was given and the first line's baseline (#1013), both from the
/// same Parley build.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IfcMeasure {
    /// The content-box width (`InlineLayout::measured_width`).
    pub width: f32,
    /// The content-box height.
    pub height: f32,
    /// The first line's baseline, from the top of the **content** box, or
    /// `None` when the root laid out no line. The measure closure adds the
    /// box's top padding and border before handing it to Taffy, which
    /// measures baselines from the border-box top.
    pub first_baseline: Option<f32>,
    /// The content height and first baseline of the lines broken at
    /// [`Self::width`] when it is wider than the room: what a box sized by
    /// its content is laid out with (#2425), where a box given the room as
    /// its width keeps [`Self::height`]. `None` until a measure of such a box
    /// has broken them.
    pub at_width: Option<(f32, Option<f32>)>,
}

impl IfcRootMeasures {
    /// A root is typically measured under three or four available spaces per
    /// width (min-content, max-content, the definite width, and a flex
    /// item's re-measures). Eight keeps a live resize from growing the entry
    /// without bound: every new width used to be one more entry for as long
    /// as the root lived.
    pub const MAX_SIZES: usize = 8;

    /// The measure answered under `bits`, if any.
    pub fn get(&self, bits: u32) -> Option<IfcMeasure> {
        self.sizes
            .iter()
            .rev()
            .find(|(b, _)| *b == bits)
            .map(|&(_, s)| s)
    }

    /// Record the measure answered under `bits`, replacing an older one.
    pub fn insert(&mut self, bits: u32, size: IfcMeasure) {
        self.sizes.retain(|(b, _)| *b != bits);
        if self.sizes.len() >= Self::MAX_SIZES {
            self.sizes.remove(0);
        }
        self.sizes.push((bits, size));
    }
}
