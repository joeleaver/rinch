//! What paint and layout ask of a [`ComputedStyle`] beyond its fields: the
//! background layers' geometry and image URLs, resolved colours and line
//! height, and whether a filter is in force.

use super::*;

impl ComputedStyle {
    /// The first background layer's geometry (#1142): `background_size`,
    /// the two positions, the two repeats and `background_origin`.
    pub fn first_background_geometry(&self) -> BackgroundLayerGeometry {
        BackgroundLayerGeometry {
            size: self.background_size,
            position_x: self.background_position_x,
            position_y: self.background_position_y,
            repeat_x: self.background_repeat_x,
            repeat_y: self.background_repeat_y,
            origin: self.background_origin,
        }
    }

    /// Every `url()` among the background layers, first layer first (#1142).
    pub fn background_image_urls(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.background)
            .chain(self.background_layers.iter().map(|l| &l.image))
            .filter_map(|b| match b {
                BackgroundValue::Image { url } => Some(url.as_str()),
                _ => None,
            })
    }

    /// Every `url()` paint loads for this style: the background layers'
    /// ([`Self::background_image_urls`]) and then the `mask-image` layers'
    /// (#2099).
    pub fn paint_image_urls(&self) -> impl Iterator<Item = &str> {
        self.background_image_urls()
            .chain(self.mask_image.iter().filter_map(|l| match &l.image {
                BackgroundValue::Image { url } => Some(url.as_str()),
                _ => None,
            }))
    }

    /// Get the background color (convenience accessor for BackgroundValue::Color).
    pub fn background_color(&self) -> Option<peniko::Color> {
        match &self.background {
            BackgroundValue::Color(c) => Some(*c),
            _ => None,
        }
    }

    /// Get the effective border color for a side (for backwards compat).
    pub fn border_color(&self) -> Option<peniko::Color> {
        self.border_top_color
    }

    /// Resolve `line-height` to pixels against this style's `font-size`.
    ///
    /// `normal` is the primary font's normal line ([`Self::normal_line_px`],
    /// #3731): what a `vertical-align` percentage, a list marker's leading
    /// and an empty line box are sized by, as Chrome 159 sizes them.
    pub fn line_height_px(&self) -> f32 {
        match self.line_height {
            LineHeightValue::Normal => self.normal_line_px(),
            LineHeightValue::Relative(r) => self.font_size * r,
            LineHeightValue::Absolute(px) => px,
        }
    }

    /// The used `line-height: normal` of this style's primary font at its
    /// `font-size` ([`NormalLine::line_px`], #3731), whatever its declared
    /// `line-height`: its rounded ascent, descent and line gap. Less the
    /// gap it is its text's content area, the height Chrome 159 draws a
    /// caret (`form_control::field_caret_height`: 24px in 20px Inter, 26 in
    /// Space Grotesk, at `line-height: 40px` as at `normal`). `1.2em` where
    /// no font's metrics were read ([`ComputedStyle::normal_line`]).
    pub fn normal_line_px(&self) -> f32 {
        match self.normal_line {
            Some(line) => line.line_px(self.font_size),
            None => self.font_size * 1.2,
        }
    }

    /// The primary font's ascent at this style's `font-size`, in px and not
    /// rounded ([`ComputedStyle::normal_line`]); `None` where no font's
    /// metrics were read. A text control's caret stands this far above its
    /// baseline, rounded to a whole px and scaled, whatever font a fallback glyph
    /// on its line comes from (#3755, `form_control::field_caret_position`).
    pub fn normal_ascent_px(&self) -> Option<f32> {
        self.normal_line
            .map(|line| EffectiveFontSize::of(self.font_size).px(line.ascent))
    }

    /// [`Self::normal_ascent_px`]'s counterpart below the baseline: the
    /// primary font's descent at this style's `font-size`, in px and not
    /// rounded. An editor's caret reaches this far below its text's
    /// baseline (#3780, `text_query::caret_box_for_offset_with_affinity`).
    pub fn normal_descent_px(&self) -> Option<f32> {
        self.normal_line
            .map(|line| EffectiveFontSize::of(self.font_size).px(line.descent))
    }

    /// The primary font's content area, `(ascent, descent)` in px, each
    /// rounded to a whole px as a glyph run's are; `None` where no font's
    /// metrics were read. Chrome 159 draws an inline element's background
    /// and its text's selection over this box around the element's
    /// baseline, beside a glyph a fallback face drew too (#3790), and an
    /// editor's caret as tall as it (#3780). At `font-size: 0` it is empty,
    /// `(0, 0)`, though no face is read at that size: Chrome 159 rings a
    /// moved `font-size: 0` span holding an inline-block round the box
    /// alone (#3838).
    pub fn content_area_px(&self) -> Option<(f32, f32)> {
        if self.font_size == 0.0 {
            return Some((0.0, 0.0));
        }
        Some((
            self.normal_ascent_px()?.round(),
            self.normal_descent_px()?.round(),
        ))
    }

    /// Whether `filter` or `backdrop-filter` is not `none` (#542, #2719): a
    /// box with any filter function, an identity one such as `brightness(1)`
    /// and a `blur()` included, is a stacking context and the containing
    /// block of its absolute and fixed descendants (Filter Effects 1 §5 and 2
    /// §3, measured in Chrome 157). The real computation behind
    /// [`crate::node::Node::has_filter`], which this cascade is the **only**
    /// caller of.
    ///
    /// Cascade-time only (#729 perf review): `Node::creates_stacking_context`
    /// is on the hit-test and paint hot paths — walked once per node per
    /// pointer move and per frame — so asking `ComputedStyle` there measured
    /// as a real regression (CI Perf: `shell::pointer_move_warm.warm_x50`
    /// +11.95%, `pointer_move_cold.cold` +9.76%, `hover_frame.partial_repaint`
    /// +3.56%, when it compared four filter scalars). Call this once, at the
    /// point a node's `ComputedStyle` is finalized (`style_resolution/taffy_sync/cascade.rs`'s
    /// `adjust_cascaded_style`, and the pseudo-element cascade in
    /// `style_resolution/pseudo.rs`), and cache the answer in
    /// `Node::filter_creates_stacking_context`; nothing else should call this
    /// per-frame.
    pub fn has_filter(&self) -> bool {
        !self.filter.is_empty() || !self.backdrop_filter.is_empty()
    }

    /// Whether `backdrop-filter` changes the backdrop at all (#2719): a list
    /// of identity functions only — the component library's
    /// `blur(var(--rinch-modal-overlay-blur, 0))` above all — is still a
    /// stacking context ([`Self::has_filter`]) but draws nothing, so paint
    /// skips its backdrop entirely.
    pub fn has_backdrop_effect(&self) -> bool {
        self.backdrop_filter.iter().any(|f| !f.is_identity())
    }

    /// Whether the `filter` list has a function that moves pixels
    /// ([`FilterOp::moves_pixels`]: a `blur()` or a `drop-shadow()`), so paint
    /// draws the box through an offscreen raster (`paint::filter`, #2719)
    /// rather than the colour overlays.
    pub fn has_raster_filter(&self) -> bool {
        self.filter.iter().any(FilterOp::moves_pixels)
    }
}
