//! Which CSS properties a transition or an animation can move
//! ([`TransitionProperty`]), and what moving each one invalidates.

// =============================================================================
// TransitionProperty — which CSS properties can be transitioned
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransitionProperty {
    All,
    Opacity,
    BackgroundColor,
    Color,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    Width,
    Height,
    PaddingTop,
    PaddingRight,
    PaddingBottom,
    PaddingLeft,
    MarginTop,
    MarginRight,
    MarginBottom,
    MarginLeft,
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
    BorderRadiusTopLeft,
    BorderRadiusTopRight,
    BorderRadiusBottomRight,
    BorderRadiusBottomLeft,
    FontSize,
    Transform,
    /// `visibility`, interpolated by css-values-4's rule for it: a discrete
    /// step in which every progress strictly between 0 and 1 is `visible` when
    /// either end is (#759). See [`interpolate_visibility`](super::value::interpolate_visibility).
    Visibility,
    /// `background-position-x` of the first background layer (#468).
    BackgroundPositionX,
    /// `background-position-y` of the first background layer (#468).
    BackgroundPositionY,
    /// SVG's `fill` (#3308): a colour against a colour interpolates; `none`
    /// and `currentcolor` are discrete.
    Fill,
    /// SVG's `stroke`, as [`Self::Fill`].
    Stroke,
    /// SVG's `fill-opacity`.
    FillOpacity,
    /// SVG's `stroke-opacity`.
    StrokeOpacity,
    /// SVG's `stroke-width`.
    StrokeWidth,
    /// SVG's `stroke-dasharray`: item by item when the two lists are the same
    /// length, else discrete.
    StrokeDasharray,
    /// SVG's `stroke-dashoffset`.
    StrokeDashoffset,
    /// SVG's `cx` (a circle's or an ellipse's centre).
    Cx,
    /// SVG's `cy`.
    Cy,
    /// SVG's `r` (a circle's radius).
    R,
    /// SVG's `rx` (an ellipse's or a rect's horizontal radius): a length
    /// against `auto` is discrete.
    Rx,
    /// SVG's `ry`, as [`Self::Rx`].
    Ry,
    /// SVG's `x` (a rect's left edge).
    X,
    /// SVG's `y`.
    Y,
    /// SVG's `d` (a path's data): number by number when both paths have the
    /// same commands once made absolute, else discrete
    /// ([`SvgPath::interpolate`](crate::computed_style::svg_path::SvgPath::interpolate)).
    D,
    /// `min-width` (#3399): `auto` against a length is discrete.
    MinWidth,
    /// `min-height`, as [`Self::MinWidth`].
    MinHeight,
    /// `max-width`: `none` against a length is discrete.
    MaxWidth,
    /// `max-height`, as [`Self::MaxWidth`].
    MaxHeight,
    /// `top` (#3399): `auto` against a length is discrete.
    Top,
    /// `right`, as [`Self::Top`].
    Right,
    /// `bottom`, as [`Self::Top`].
    Bottom,
    /// `left`, as [`Self::Top`].
    Left,
    /// `row-gap` (#3399): `normal` against a length is discrete.
    RowGap,
    /// `column-gap`, as [`Self::RowGap`].
    ColumnGap,
    /// `flex-basis` (#3399): `auto`, `content` and the sizing keywords
    /// against a length are discrete.
    FlexBasis,
}

/// All individual animatable properties (excluding All).
pub(crate) const _ALL_ANIMATABLE: &[TransitionProperty] = &[
    TransitionProperty::Opacity,
    TransitionProperty::BackgroundColor,
    TransitionProperty::Color,
    TransitionProperty::BorderTopColor,
    TransitionProperty::BorderRightColor,
    TransitionProperty::BorderBottomColor,
    TransitionProperty::BorderLeftColor,
    TransitionProperty::Width,
    TransitionProperty::Height,
    TransitionProperty::PaddingTop,
    TransitionProperty::PaddingRight,
    TransitionProperty::PaddingBottom,
    TransitionProperty::PaddingLeft,
    TransitionProperty::MarginTop,
    TransitionProperty::MarginRight,
    TransitionProperty::MarginBottom,
    TransitionProperty::MarginLeft,
    TransitionProperty::BorderTopWidth,
    TransitionProperty::BorderRightWidth,
    TransitionProperty::BorderBottomWidth,
    TransitionProperty::BorderLeftWidth,
    TransitionProperty::BorderRadiusTopLeft,
    TransitionProperty::BorderRadiusTopRight,
    TransitionProperty::BorderRadiusBottomRight,
    TransitionProperty::BorderRadiusBottomLeft,
    TransitionProperty::FontSize,
    TransitionProperty::Transform,
    TransitionProperty::Visibility,
    TransitionProperty::BackgroundPositionX,
    TransitionProperty::BackgroundPositionY,
    TransitionProperty::Fill,
    TransitionProperty::Stroke,
    TransitionProperty::FillOpacity,
    TransitionProperty::StrokeOpacity,
    TransitionProperty::StrokeWidth,
    TransitionProperty::StrokeDasharray,
    TransitionProperty::StrokeDashoffset,
    TransitionProperty::Cx,
    TransitionProperty::Cy,
    TransitionProperty::R,
    TransitionProperty::Rx,
    TransitionProperty::Ry,
    TransitionProperty::X,
    TransitionProperty::Y,
    TransitionProperty::D,
    TransitionProperty::MinWidth,
    TransitionProperty::MinHeight,
    TransitionProperty::MaxWidth,
    TransitionProperty::MaxHeight,
    TransitionProperty::Top,
    TransitionProperty::Right,
    TransitionProperty::Bottom,
    TransitionProperty::Left,
    TransitionProperty::RowGap,
    TransitionProperty::ColumnGap,
    TransitionProperty::FlexBasis,
];

impl TransitionProperty {
    /// Map a CSS property name to our enum.
    pub(crate) fn from_css_name(name: &str) -> Option<Self> {
        Some(match name {
            "all" => Self::All,
            "opacity" => Self::Opacity,
            "background-color" => Self::BackgroundColor,
            "color" => Self::Color,
            "border-top-color" => Self::BorderTopColor,
            "border-right-color" => Self::BorderRightColor,
            "border-bottom-color" => Self::BorderBottomColor,
            "border-left-color" => Self::BorderLeftColor,
            "width" => Self::Width,
            "height" => Self::Height,
            "padding-top" => Self::PaddingTop,
            "padding-right" => Self::PaddingRight,
            "padding-bottom" => Self::PaddingBottom,
            "padding-left" => Self::PaddingLeft,
            "margin-top" => Self::MarginTop,
            "margin-right" => Self::MarginRight,
            "margin-bottom" => Self::MarginBottom,
            "margin-left" => Self::MarginLeft,
            "border-top-width" => Self::BorderTopWidth,
            "border-right-width" => Self::BorderRightWidth,
            "border-bottom-width" => Self::BorderBottomWidth,
            "border-left-width" => Self::BorderLeftWidth,
            "border-top-left-radius" => Self::BorderRadiusTopLeft,
            "border-top-right-radius" => Self::BorderRadiusTopRight,
            "border-bottom-right-radius" => Self::BorderRadiusBottomRight,
            "border-bottom-left-radius" => Self::BorderRadiusBottomLeft,
            "font-size" => Self::FontSize,
            "transform" => Self::Transform,
            "visibility" => Self::Visibility,
            "background-position-x" => Self::BackgroundPositionX,
            "background-position-y" => Self::BackgroundPositionY,
            "fill" => Self::Fill,
            "stroke" => Self::Stroke,
            "fill-opacity" => Self::FillOpacity,
            "stroke-opacity" => Self::StrokeOpacity,
            "stroke-width" => Self::StrokeWidth,
            "stroke-dasharray" => Self::StrokeDasharray,
            "stroke-dashoffset" => Self::StrokeDashoffset,
            "cx" => Self::Cx,
            "cy" => Self::Cy,
            "r" => Self::R,
            "rx" => Self::Rx,
            "ry" => Self::Ry,
            "x" => Self::X,
            "y" => Self::Y,
            "d" => Self::D,
            "min-width" => Self::MinWidth,
            "min-height" => Self::MinHeight,
            "max-width" => Self::MaxWidth,
            "max-height" => Self::MaxHeight,
            "top" => Self::Top,
            "right" => Self::Right,
            "bottom" => Self::Bottom,
            "left" => Self::Left,
            "row-gap" => Self::RowGap,
            "column-gap" => Self::ColumnGap,
            "flex-basis" => Self::FlexBasis,
            _ => return None,
        })
    }

    /// Whether interpolating this property changes how text **measures** — the
    /// shaped width of a run, and the number of line boxes it breaks into.
    ///
    /// A different question from [`Self::affects_layout`], which asks whether
    /// the *Taffy* style has to be rebuilt. `font-size` is the only property in
    /// this enum whose effect on a box runs through text
    /// measurement rather than through a Taffy field — it reaches a Taffy field
    /// only via a value that *uses* it, an `em` length or a `line-height`
    /// multiplier — so a frame of a `transition: font-size` re-wraps the text
    /// and leaves the box around it at the size it was measured at one frame
    /// earlier, unless the derived layout and the cached measure are dropped.
    /// That is what this predicate gates (issue #678).
    ///
    /// **The `All` arm is unreachable today**, and that is the good outcome
    /// rather than a hedge. `start_transitions` inserts under
    /// `change.property`, and the changes come from `diff_animatable` over
    /// `_ALL_ANIMATABLE`, which excludes `All`; animation keyframes carry
    /// concrete properties too. So `transition: all 150ms ease` — which
    /// `checkbox.rs` and `radio.rs` both declare — pays a text-measure
    /// invalidation only on the frames where `font-size` is what changed. The
    /// arm stays as the safe answer if a future path ever does key a map by the
    /// wildcard: a spare invalidation rather than a stale box.
    pub fn changes_text_measure(&self) -> bool {
        matches!(self, Self::FontSize | Self::All)
    }

    /// Whether this property is part of a `display: inline` element's edge
    /// boxes (#1426): its horizontal margins, borders and paddings take room
    /// on its lines, so a frame of one re-measures the text around it. Asked
    /// only of an inline element; a block's padding is a Taffy property.
    pub fn changes_inline_edge(&self) -> bool {
        matches!(
            self,
            Self::PaddingLeft
                | Self::PaddingRight
                | Self::MarginLeft
                | Self::MarginRight
                | Self::BorderLeftWidth
                | Self::BorderRightWidth
        )
    }

    /// Whether a transition on this property animates an inset (`left`,
    /// `top`, `right`, `bottom`).
    ///
    /// Asked by the `set_style` inset fast path, which writes an inset
    /// straight to `ComputedStyle` and Taffy without running the cascade's
    /// transition hooks (#280): it declines for a node whose `transition`
    /// names an inset, so such a move takes the cascade, which starts the
    /// transition (#3399) or cancels a running one. And by a transition tick,
    /// which moves a relative `display: inline` element's lines itself when
    /// one of its insets ticks.
    ///
    /// The match is exhaustive on purpose, so a new variant has to answer the
    /// question. `All` answers for whatever `_ALL_ANIMATABLE` holds.
    pub fn covers_inset(&self) -> bool {
        match self {
            Self::All => _ALL_ANIMATABLE.iter().any(|p| p.covers_inset()),
            Self::Top | Self::Right | Self::Bottom | Self::Left => true,
            Self::Opacity
            | Self::BackgroundColor
            | Self::Color
            | Self::BorderTopColor
            | Self::BorderRightColor
            | Self::BorderBottomColor
            | Self::BorderLeftColor
            | Self::Width
            | Self::Height
            | Self::PaddingTop
            | Self::PaddingRight
            | Self::PaddingBottom
            | Self::PaddingLeft
            | Self::MarginTop
            | Self::MarginRight
            | Self::MarginBottom
            | Self::MarginLeft
            | Self::BorderTopWidth
            | Self::BorderRightWidth
            | Self::BorderBottomWidth
            | Self::BorderLeftWidth
            | Self::BorderRadiusTopLeft
            | Self::BorderRadiusTopRight
            | Self::BorderRadiusBottomRight
            | Self::BorderRadiusBottomLeft
            | Self::FontSize
            | Self::Transform
            | Self::Visibility
            | Self::BackgroundPositionX
            | Self::BackgroundPositionY
            | Self::Fill
            | Self::Stroke
            | Self::FillOpacity
            | Self::StrokeOpacity
            | Self::StrokeWidth
            | Self::StrokeDasharray
            | Self::StrokeDashoffset
            | Self::Cx
            | Self::Cy
            | Self::R
            | Self::Rx
            | Self::Ry
            | Self::X
            | Self::Y
            | Self::D
            | Self::MinWidth
            | Self::MinHeight
            | Self::MaxWidth
            | Self::MaxHeight
            | Self::RowGap
            | Self::ColumnGap
            | Self::FlexBasis => false,
        }
    }

    /// Whether this property affects layout (needs Taffy re-sync).
    pub fn affects_layout(&self) -> bool {
        !matches!(
            self,
            Self::Opacity
                | Self::BackgroundColor
                | Self::Color
                | Self::BorderTopColor
                | Self::BorderRightColor
                | Self::BorderBottomColor
                | Self::BorderLeftColor
                | Self::Transform
                | Self::Visibility
                | Self::BackgroundPositionX
                | Self::BackgroundPositionY
                // SVG content is painted by its `<svg>`, never laid out.
                | Self::Fill
                | Self::Stroke
                | Self::FillOpacity
                | Self::StrokeOpacity
                | Self::StrokeWidth
                | Self::StrokeDasharray
                | Self::StrokeDashoffset
                | Self::Cx
                | Self::Cy
                | Self::R
                | Self::Rx
                | Self::Ry
                | Self::X
                | Self::Y
                | Self::D
        )
    }

    /// [`Self::affects_layout`] on `node`: a `<rect>`'s `width` and `height`
    /// are its SVG geometry, which its `<svg>` paints and nothing lays out
    /// (`svg_hints::sizes_by_geometry`, #3308), so a frame of one repaints
    /// it and runs no layout.
    pub fn affects_layout_of(&self, node: &crate::node::Node) -> bool {
        self.affects_layout()
            && !(matches!(self, Self::Width | Self::Height)
                && node.tag().is_some_and(crate::svg_hints::sizes_by_geometry))
    }

    /// Whether this is one of SVG's paint properties (#3308), which live in
    /// `ComputedStyle::svg` and reach only SVG elements.
    pub fn is_svg(&self) -> bool {
        matches!(
            self,
            Self::Fill
                | Self::Stroke
                | Self::FillOpacity
                | Self::StrokeOpacity
                | Self::StrokeWidth
                | Self::StrokeDasharray
                | Self::StrokeDashoffset
        )
    }

    /// Whether a running value of this goes through the cascade to the
    /// elements that inherit it (`style_resolution::animated_cascade`).
    /// `visibility` inherits too, by a hand-down of its own.
    pub(crate) fn inherits_by_cascade(&self) -> bool {
        matches!(self, Self::Color | Self::FontSize) || self.is_svg()
    }

    /// Whether this is one of SVG's geometry properties (#3308), which live
    /// in `ComputedStyle::svg_geometry` and reach only SVG elements. They do
    /// not inherit. A `<rect>`'s `width` and `height` are not among them:
    /// they are [`Self::Width`] and [`Self::Height`].
    pub fn is_svg_geometry(&self) -> bool {
        matches!(
            self,
            Self::Cx | Self::Cy | Self::R | Self::Rx | Self::Ry | Self::X | Self::Y | Self::D
        )
    }

    /// Whether this is one of the layout properties of #3399 (`min-*`,
    /// `max-*`, the insets, the gaps and `flex-basis`), which
    /// `transition::layout_props` reads from and writes to a style.
    pub fn is_layout_sizing(&self) -> bool {
        matches!(
            self,
            Self::MinWidth
                | Self::MinHeight
                | Self::MaxWidth
                | Self::MaxHeight
                | Self::Top
                | Self::Right
                | Self::Bottom
                | Self::Left
                | Self::RowGap
                | Self::ColumnGap
                | Self::FlexBasis
        )
    }
}
