//! [`PaintFeatures`], the `NodeTree::paint_features` group of per-document state.

/// Flags that say a document has used a paint feature, so the painter can skip
/// a pass no node needs.
///
/// A field group of [`NodeTree`](crate::NodeTree), reached as `tree.paint_features`.
pub struct PaintFeatures {
    /// Whether an inline element (or a `display: contents` wrapper) has ever
    /// computed a `text-shadow` other than its parent's (#1048), or a
    /// `-webkit-text-stroke` reaching further than its parent's (#2719). Until one
    /// has, every text run casts its IFC root's list, and paint, damage and
    /// the painted state skip the per-run walk that finds the others. Set by
    /// the cascade; sticky — clearing it would need a count nobody keeps.
    pub inline_text_shadows: bool,
    /// Whether a non-atomic inline element has ever computed an outline
    /// (#2973). Until one has, paint, damage and the clip proof do not look
    /// through an IFC's elements for the outlines drawn round their
    /// fragments (`paint::text::outlines::inline_outline_spans`). Set by the cascade;
    /// sticky, as [`Self::inline_text_shadows`] is.
    pub inline_outlines: bool,
    /// Whether any element has ever computed a `filter` that moves pixels
    /// (`blur()`, `drop-shadow()`, #2719). Until one has, damage does not
    /// walk a dirty node's ancestors for the blur reach that spreads its
    /// change (`paint::filter::ancestor_reach`). Set by the cascade; sticky.
    pub raster_filters: bool,
    /// Whether any element has ever computed a `backdrop-filter` that changes
    /// something (`ComputedStyle::has_backdrop_effect`, #2719).
    /// Until one has, paint keeps no stack of backdrop roots and damage
    /// grows nothing for one. Set by the cascade; sticky.
    pub backdrop_filters: bool,
    /// Whether any element has ever computed `font-synthesis-weight: none`
    /// (#2296). Until one has, paint draws every faux-bold run emboldened
    /// without looking per element. Set by the cascade; sticky.
    pub font_synthesis_weight_off: bool,
    /// Whether any element has ever computed a `-webkit-text-fill-color`,
    /// a `-webkit-text-stroke` or a `background-clip: text` (#2719). Until
    /// one has, paint draws every run in its brush without looking per
    /// element. Set by the cascade; sticky.
    pub text_paint_effects: bool,
    /// Whether any element has ever carried a `data-viewport`. Until one
    /// has, no paint can erase through a clip, and the GPU painter keeps no
    /// scene apart for one (`paint::vello_painter`'s `erase`, #3927). Set by
    /// the attribute's write; sticky.
    pub(crate) viewports: bool,
}

impl PaintFeatures {
    /// The state of a new document.
    pub fn new() -> Self {
        Self {
            inline_text_shadows: false,
            inline_outlines: false,
            raster_filters: false,
            backdrop_filters: false,
            font_synthesis_weight_off: false,
            text_paint_effects: false,
            viewports: false,
        }
    }
}

impl Default for PaintFeatures {
    fn default() -> Self {
        Self::new()
    }
}
