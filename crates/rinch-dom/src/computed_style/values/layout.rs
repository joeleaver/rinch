//! `display`, `position`, the sizes and lengths of the box model,
//! `overflow` and `aspect-ratio`: the values that say how a box is laid out
//! and how big it is.

use serde::Serialize;

/// CSS display property values.
///
/// The **authority on the declared value**, as against
/// [`crate::node::DisplayMode`], which coarsens several of these into one
/// answer for the layout passes. Their **insides** are told apart here and
/// almost nowhere else: `inline-block`, `inline-flex` and `inline-grid` all
/// carry an inline-level *outside* into `DisplayMode`, while which formatting
/// context their children get is carried by [`Self::to_taffy`].
///
/// "Almost", because of one exception, and it is the only place `DisplayMode`
/// answers about an inside: [`crate::node::DisplayMode::is_block_container`],
/// which admits `inline-block` since #592. It can, because the three atomic
/// inlines are three distinct `DisplayMode` variants; the coarsening that keeps
/// this type the authority is over the *block-level* values, where `grid`,
/// `contents` and `none` all arrive as `DisplayMode::Block`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum DisplayValue {
    #[default]
    Flex,
    Block,
    Grid,
    None,
    Contents,
    Inline,
    InlineBlock,
    InlineFlex,
    /// `display: inline-grid` — inline-level outside, grid container inside
    /// (#607).
    ///
    /// A variant only since #607. Before it, `display_from_stylo` folded this
    /// value into [`Self::Grid`], so `(Inline, Grid)` and `(Block, Grid)`
    /// arrived at `style_resolution` as the same value — and an `inline-grid`
    /// box was therefore classified block-level and ended the inline run it
    /// should have joined.
    InlineGrid,
    /// `display: list-item` (#725) — **block-outside, flow-inside** only: a
    /// block box with a marker. Stylo carries "is a list item" as an
    /// orthogonal bit on `Display` (`Display::is_list_item`), so
    /// `display_from_stylo` returns this for `list-item` / `block list-item`
    /// and lets `inline list-item` take its plain `(outside, inside)` value —
    /// it stays inline-level, as in Chrome 153. (Stylo's servo build rejects
    /// `flex list-item`, `grid list-item` and the `flow-root` forms.)
    ///
    /// It lays out as [`Self::Block`] does, and every layout site that asks
    /// for `Block` must ask for this too (`to_taffy` → `taffy::Display::Block`,
    /// `DisplayMode::Block`). The marker
    /// itself does not read this value: `resolve_list_marker` reads Stylo's
    /// `is_list_item()`.
    ListItem,
}

/// Which part of a CSS table a box is, from its computed `display`.
///
/// `display_from_stylo` maps a table to [`DisplayValue::Grid`], a row or row
/// group to [`DisplayValue::Contents`] and a cell or caption to
/// [`DisplayValue::Block`], so `display` alone cannot say. See `table_layout`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum TablePart {
    /// Not a table part.
    #[default]
    None,
    /// `table` / `inline-table`.
    Table,
    /// `table-row-group`.
    RowGroup,
    /// `table-header-group`: its rows come first, wherever it stands.
    HeaderGroup,
    /// `table-footer-group`: its rows come last, wherever it stands.
    FooterGroup,
    /// `table-row`.
    Row,
    /// `table-cell`.
    Cell,
    /// A column or a column group.
    Other,
    /// `table-caption`: a table part, but not an internal table box.
    Caption,
}

impl TablePart {
    /// Whether a box of this part, as a child of a table, is a row of its
    /// own or a group of them.
    pub fn is_row_like(self) -> bool {
        matches!(
            self,
            Self::RowGroup | Self::HeaderGroup | Self::FooterGroup | Self::Row
        )
    }

    /// Whether this is an internal table box (css-tables-3: a row, a row
    /// group, a cell, a column or a column group — not the table and not a
    /// caption). `aspect-ratio` does not apply to one (css-sizing-4 §5.1,
    /// #1286; Chrome 155).
    pub fn is_internal(self) -> bool {
        self.is_row_like() || matches!(self, Self::Cell | Self::Other)
    }
}

impl DisplayValue {
    /// Whether this box is a flex or grid container (either outside): its
    /// own text runs are anonymous flex / grid items. Such an item does not
    /// clip, so its text never takes the container's `text-overflow`
    /// ellipsis (#904, measured in Chrome 153).
    pub fn is_flex_or_grid_container(self) -> bool {
        matches!(
            self,
            Self::Flex | Self::InlineFlex | Self::Grid | Self::InlineGrid
        )
    }

    /// Convert to Taffy Display — the **inside** of the display value, i.e.
    /// which formatting context this box's children get.
    ///
    /// Each `inline-*` value answers exactly what its block-level partner does,
    /// because that pair differs only in its outside: `inline-block` → `Block`
    /// (#592), `inline-flex` → `Flex`, `inline-grid` → `Grid` (#607).
    ///
    /// **Not injective**, and several passes turn on that. `inline`, `block` and
    /// `inline-block` all give `Block`; `flex`, `inline-flex` and `contents` all
    /// give `Flex`; `grid` and `inline-grid` both give `Grid`. So a Taffy-style
    /// comparison cannot detect a display change — see the `ifc_dirty` trigger
    /// in `style_resolution`, which asks [`crate::node::DisplayMode`] instead.
    pub fn to_taffy(&self) -> taffy::Display {
        match self {
            Self::Flex | Self::InlineFlex => taffy::Display::Flex,
            Self::Block | Self::ListItem => taffy::Display::Block,
            Self::Grid | Self::InlineGrid => taffy::Display::Grid,
            Self::None => taffy::Display::None,
            Self::Contents => taffy::Display::Flex, // transparent container
            Self::Inline => taffy::Display::Block,  // inline handled by IFC
            // #592: a block container on the inside, like its `block` partner.
            Self::InlineBlock => taffy::Display::Block,
        }
    }
}

/// CSS position property values.
///
/// The default is `Static`, which is what CSS says the initial value of
/// `position` is — and, less obviously, the only value that keeps a node which
/// never reaches Stylo out of the stacking machinery.
///
/// This used to default to `Relative`, which looked harmless because
/// [`PositionValue::to_taffy`] maps `Static` and `Relative` to the same Taffy
/// position, so layout could not tell the two apart. Paint could. Style
/// resolution runs on elements only — `resolve_styles_recursive` returns early
/// for anything that is not an element — so every *text* node in the document
/// keeps `ComputedStyle::default()` for its whole life, and with `Relative` as
/// the default that made `is_positioned_z_auto` in `crate::stacking` answer
/// `true` for all of them. A positioned `z-index: auto` box is hoisted out of
/// its parent and painted from the nearest stacking-context ancestor's
/// sequence, so every text node was, and the guard that stops an IFC root's
/// children being drawn a second time (`already_drawn_inline` in
/// `crate::paint`) only recognises a child it is itself the `ifc_root` of. A
/// hoisted text node arrives at an *ancestor*, where that test cannot match, so
/// every run of text in an inline formatting context was painted twice: once by
/// its IFC root, out of the Parley layout that carries `text-transform`,
/// `letter-spacing` and the inline styling; and once by the standalone text
/// path in `paint_node`, which has none of that and draws the raw DOM string at
/// the IFC root's own box origin.
///
/// Both copies land on the same pixels when the run has no `text-transform`, no
/// `letter-spacing` and no padding on the root to displace the content box —
/// which is most text, which is why this survived so long looking like nothing
/// worse than slightly heavy antialiasing. Where it does not, you see it: a
/// group header styled `text-transform: uppercase; letter-spacing: 0.16em` drew
/// "SOLID" with "Solid" struck through it, at two widths, and a chip with
/// `padding: 6px 12px` drew its label twice, a line and a padding apart. Found
/// on an Android device (card K20) and reproducible on the desktop the whole
/// time; nothing about it was platform-specific.
///
/// `Static` costs nothing at layout time — `to_taffy` still returns
/// `taffy::Position::Relative` for it — and `is_positioned_z_auto` is the only
/// place in the tree that asks whether a position is non-static, so this is a
/// one-predicate change with the whole of the double paint behind it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum PositionValue {
    Relative,
    Absolute,
    Fixed,
    #[default]
    Static,
    Sticky,
}

impl PositionValue {
    /// Convert to Taffy Position.
    pub fn to_taffy(&self) -> taffy::Position {
        match self {
            Self::Absolute | Self::Fixed => taffy::Position::Absolute,
            Self::Relative | Self::Static | Self::Sticky => taffy::Position::Relative,
        }
    }
}

/// A CSS **intrinsic sizing keyword** (css-sizing-3 §5, css-sizing-4 §4).
///
/// They lay out on `width`, `height` and `flex-basis` (#691) and not on
/// `min-*`/`max-*` (#1275) — see [`DimensionValue::Intrinsic`]. The keyword is
/// carried this far rather than folded into `Auto` at style conversion so that
/// a consumer can tell a declared `max-content` from an undeclared size
/// (#626): `Auto` means the author wrote `auto` (or nothing).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum IntrinsicSize {
    /// `max-content` — the box's preferred size, laid out with no wrapping.
    MaxContent,
    /// `min-content` — the box's smallest size that avoids overflow.
    MinContent,
    /// `fit-content`, i.e. `min(max-content, max(min-content, stretch))`.
    FitContent,
    /// `stretch` — fill the containing block's remaining space, margin box
    /// included. `-webkit-fill-available` lands here too: Chrome 150 computes
    /// the prefixed spelling to `stretch` (measured — `getComputedStyle` on
    /// `min-width: -webkit-fill-available` answers `stretch`).
    Stretch,
}

impl IntrinsicSize {
    /// The Taffy keyword for `width`/`height`/`flex-basis` (#691).
    pub fn to_taffy(self) -> taffy::Dimension {
        match self {
            Self::MaxContent => taffy::Dimension::max_content(),
            Self::MinContent => taffy::Dimension::min_content(),
            Self::FitContent => taffy::Dimension::fit_content(),
            Self::Stretch => taffy::Dimension::stretch(),
        }
    }

    /// The keyword as an author would write it, for diagnostics.
    pub fn css_name(self) -> &'static str {
        match self {
            Self::MaxContent => "max-content",
            Self::MinContent => "min-content",
            Self::FitContent => "fit-content",
            Self::Stretch => "stretch",
        }
    }
}

/// CSS dimension value (width, height, min-*, max-*).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub enum DimensionValue {
    #[default]
    Auto,
    Length(f32),
    Percent(f32),
    /// A mixed `calc()` combining a length and a percentage (#278/#404):
    /// resolves to `px + pct * basis` (`pct` is a fraction, 0.5 = 50%).
    /// A non-affine calc (`min()`/`max()`/`clamp()` inside) is stored as its
    /// large-basis linearization — see `from_stylo/calc.rs`.
    Calc {
        px: f32,
        pct: f32,
    },
    /// An intrinsic sizing keyword.
    ///
    /// **On `width`, `height` and `flex-basis` it lays out** (#691):
    /// [`DimensionValue::to_taffy`] hands Taffy 0.14 the keyword itself, which
    /// lays it out on any box it computes as a child. Two kinds of box are not
    /// that, and rinch resolves the keyword itself for them:
    ///
    /// - an **atomic inline** is computed as a Taffy *root*, and a root
    ///   ignores its own size keyword — `ifc/inline_block_measure.rs::resolve_root_width_keyword`
    ///   measures the width keywords there, and
    ///   `ifc/percentages.rs::pin_containing_block_sizes` resolves `height: stretch`
    ///   against a definite containing-block height (#1277);
    /// - an out-of-flow box whose containing block is the **viewport** would
    ///   take `stretch` from its Taffy parent — `out_of_flow/size.rs` bakes it from
    ///   the viewport.
    ///
    /// **On `min-*`/`max-*` it still lays out as `auto`** (#1275): Taffy 0.14
    /// stores those as `LengthPercentageAuto`, which has no keyword, so
    /// [`DimensionValue::to_taffy_lpa`] answers `auto`. The declaration is at
    /// least inspectable — the MCP's `GetComputedStyles` serializes this enum
    /// (`{"Intrinsic": "MaxContent"}`) — and `from_stylo` prints one line per
    /// such property and keyword per process.
    ///
    /// All four keywords reach this variant, `-webkit-fill-available` folding
    /// into `Stretch`. `fit-content(<length-percentage>)` does not — it is
    /// `clamp(min-content, <lp>, max-content)`, a different value from the bare
    /// keyword, so it stays `Auto` and is reported separately.
    ///
    /// None of them is gated: Stylo guards `stretch`, `-webkit-fill-available`
    /// and `fit-content()` on `layout.css.stretch-size-keyword.enabled`,
    /// `layout.css.webkit-fill-available.enabled` and
    /// `layout.css.fit-content-function.enabled`, which `stylo_static_prefs`
    /// defaults to `true` and `set_stylo_prefs` leaves alone.
    Intrinsic(IntrinsicSize),
}

impl DimensionValue {
    /// Convert to Taffy Dimension.
    ///
    /// A `Calc` cannot be represented in a Taffy value — Taffy's calc pointer
    /// (`CompactLength::calc`) only works for callers implementing the
    /// layout-tree traits themselves; `TaffyTree`'s `resolve_calc_value` is
    /// hardcoded to `0.0` (taffy-0.14.0, `src/tree/taffy_tree.rs:387`). So the
    /// length part goes in as a *seed* and `resolve_layout_calcs`
    /// (`calc_layout.rs`) overwrites it with the resolved length before a
    /// layout result is read — on the converged path; a run that hits the
    /// fixpoint's iteration cap reads the last iterate (see `calc_layout.rs`).
    /// An [`Intrinsic`](Self::Intrinsic) keyword goes in as Taffy's own
    /// keyword (#691; [`IntrinsicSize::to_taffy`]).
    pub fn to_taffy(&self) -> taffy::Dimension {
        match self {
            Self::Auto => taffy::Dimension::auto(),
            Self::Length(v) => taffy::Dimension::length(*v),
            Self::Percent(v) => taffy::Dimension::percent(*v),
            Self::Calc { px, .. } => taffy::Dimension::length(px.max(0.0)),
            Self::Intrinsic(k) => k.to_taffy(),
        }
    }

    /// Convert to the `LengthPercentageAuto` Taffy 0.14 stores `min_size` and
    /// `max_size` as. Same mapping as [`Self::to_taffy`]; an
    /// [`Intrinsic`](Self::Intrinsic) keyword goes in as `auto`, since Taffy's
    /// min/max sizes have no keyword representation at all (#1275).
    pub fn to_taffy_lpa(&self) -> taffy::LengthPercentageAuto {
        match self {
            Self::Auto => taffy::LengthPercentageAuto::auto(),
            Self::Length(v) => taffy::LengthPercentageAuto::length(*v),
            Self::Percent(v) => taffy::LengthPercentageAuto::percent(*v),
            Self::Calc { px, .. } => taffy::LengthPercentageAuto::length(px.max(0.0)),
            Self::Intrinsic(_) => taffy::LengthPercentageAuto::auto(),
        }
    }

    /// Whether the author wrote `auto` (or nothing).
    ///
    /// This is the **specified** value: it answers `false` for an intrinsic
    /// keyword, which lays out as itself (#691) — ask
    /// [`Self::is_auto_or_keyword`] for "no declared length".
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }

    /// Whether the author declared no size here: `auto`, or a sizing keyword.
    ///
    /// Either way the used size is derived — from the content or from the
    /// containing block — rather than read off the declaration.
    /// It is **not** "lays out like `auto`": since #691 the keywords lay out as
    /// themselves on `width`/`height`/`flex-basis`.
    pub fn is_auto_or_keyword(&self) -> bool {
        matches!(self, Self::Auto | Self::Intrinsic(_))
    }

    /// Whether a box with this size fills the space between two paired insets
    /// of a positioned box: `auto` and `stretch` do, a content keyword
    /// (`max-content`, `min-content`, `fit-content`) keeps its measured size.
    pub fn fills_between_insets(&self) -> bool {
        matches!(self, Self::Auto | Self::Intrinsic(IntrinsicSize::Stretch))
    }

    /// The intrinsic sizing keyword the author wrote, if any.
    pub fn intrinsic(&self) -> Option<IntrinsicSize> {
        match self {
            Self::Intrinsic(k) => Some(*k),
            _ => None,
        }
    }

    /// The resolved length a `Calc` takes at `basis`, floored at zero the way
    /// stylo's own `resolve()` floors a non-negative property. `None` for
    /// every other variant — Taffy resolves those itself.
    pub fn resolve_calc(&self, basis: f32) -> Option<f32> {
        match self {
            Self::Calc { px, pct } => Some((px + pct * basis).max(0.0)),
            _ => None,
        }
    }
}

/// CSS length-percentage value (padding, border-width, gap).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum LengthPercentageValue {
    #[default]
    Zero,
    Length(f32),
    Percent(f32),
    /// A mixed `calc()` combining a length and a percentage (#278/#404):
    /// resolves to `px + pct * basis` (`pct` is a fraction, 0.5 = 50%).
    /// The pair is the *unclamped* affine; a consumer of a non-negative
    /// property (padding, gap, border-radius) floors the resolution at zero
    /// itself, because this enum also carries `transform-origin`, which may
    /// legally resolve negative. A non-affine calc is stored as its
    /// large-basis linearization — see `from_stylo/calc.rs`.
    Calc {
        px: f32,
        pct: f32,
    },
}

impl LengthPercentageValue {
    /// Convert to Taffy LengthPercentage.
    ///
    /// A `Calc` cannot be represented in a Taffy value (see
    /// [`DimensionValue::to_taffy`]); the clamped length part is a seed that
    /// `resolve_layout_calcs` (`calc_layout.rs`) overwrites with the resolved
    /// length before a layout result is read (converged path; see there).
    /// Every Taffy consumer of this enum (padding, gap) is non-negative,
    /// hence the floor.
    pub fn to_taffy(&self) -> taffy::LengthPercentage {
        match self {
            Self::Zero => taffy::LengthPercentage::length(0.0),
            Self::Length(v) => taffy::LengthPercentage::length(*v),
            Self::Percent(v) => taffy::LengthPercentage::percent(*v),
            Self::Calc { px, .. } => taffy::LengthPercentage::length(px.max(0.0)),
        }
    }

    /// Get as f32 length (resolving percentage against container size).
    ///
    /// A `Calc` resolves unclamped — `transform-origin` may be negative; a
    /// non-negative consumer (border-radius) floors the result itself.
    pub fn resolve(&self, container_size: f32) -> f32 {
        match self {
            Self::Zero => 0.0,
            Self::Length(v) => *v,
            Self::Percent(v) => *v * container_size,
            Self::Calc { px, pct } => *px + *pct * container_size,
        }
    }

    /// Get as f32 length (percentages return 0.0).
    pub fn to_px(&self) -> f32 {
        match self {
            Self::Zero => 0.0,
            Self::Length(v) => *v,
            Self::Percent(_) => 0.0,      // Percentages need container size
            Self::Calc { px, .. } => *px, // the percentage part needs container size
        }
    }
}

/// CSS length-percentage-auto value (margin, inset).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub enum LengthPercentageAutoValue {
    #[default]
    Auto,
    Length(f32),
    Percent(f32),
    /// A mixed `calc()` combining a length and a percentage (#278/#404):
    /// resolves to `px + pct * basis` (`pct` is a fraction, 0.5 = 50%).
    /// Never clamped — margins and insets are legally negative. A non-affine
    /// calc is stored as its large-basis linearization — see
    /// `from_stylo/calc.rs`.
    Calc {
        px: f32,
        pct: f32,
    },
}

impl LengthPercentageAutoValue {
    /// Convert to Taffy LengthPercentageAuto.
    ///
    /// A `Calc` cannot be represented in a Taffy value (see
    /// [`DimensionValue::to_taffy`]); the length part is a seed that
    /// `resolve_layout_calcs` (`calc_layout.rs`) overwrites with the resolved
    /// length before a layout result is read (converged path; see
    /// `calc_layout.rs`). No floor — margins and insets are legally negative.
    pub fn to_taffy(&self) -> taffy::LengthPercentageAuto {
        match self {
            Self::Auto => taffy::LengthPercentageAuto::auto(),
            Self::Length(v) => taffy::LengthPercentageAuto::length(*v),
            Self::Percent(v) => taffy::LengthPercentageAuto::percent(*v),
            Self::Calc { px, .. } => taffy::LengthPercentageAuto::length(*px),
        }
    }

    /// Get as f32 length (returns 0.0 for Auto or Percent).
    pub fn to_px(&self) -> f32 {
        match self {
            Self::Length(v) => *v,
            Self::Auto | Self::Percent(_) => 0.0,
            Self::Calc { px, .. } => *px, // the percentage part needs a reference size
        }
    }

    /// Resolve to a concrete pixel value given a reference size.
    /// Returns None for Auto.
    pub fn resolve(&self, reference: f32) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Length(v) => Some(*v),
            Self::Percent(v) => Some(*v * reference),
            Self::Calc { px, pct } => Some(*px + *pct * reference),
        }
    }
}

/// CSS overflow property values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum OverflowValue {
    #[default]
    Visible,
    Hidden,
    Scroll,
    Clip,
    Auto,
}

impl OverflowValue {
    /// Convert to Taffy Overflow.
    pub fn to_taffy(&self) -> taffy::Overflow {
        match self {
            Self::Visible => taffy::Overflow::Visible,
            Self::Hidden => taffy::Overflow::Hidden,
            Self::Scroll | Self::Auto => taffy::Overflow::Scroll,
            Self::Clip => taffy::Overflow::Clip,
        }
    }
}

/// CSS `aspect-ratio` (css-sizing-4 §2, #1286): `auto`, `<ratio>`, or
/// `auto <ratio>`. `ratio` is width / height, `None` for `auto` alone and for
/// a degenerate ratio (`0 / 1`, `1 / 0`), which behaves as `auto`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AspectRatioValue {
    /// The `auto` keyword: a box with a natural aspect ratio uses that one.
    pub auto: bool,
    /// The preferred ratio, width / height.
    pub ratio: Option<f32>,
}

impl Default for AspectRatioValue {
    fn default() -> Self {
        Self {
            auto: true,
            ratio: None,
        }
    }
}

impl AspectRatioValue {
    /// The ratio a box with natural ratio `natural` (a replaced element's;
    /// `None` for everything else) is laid out with: a `<ratio>` without
    /// `auto` replaces the natural one, `auto <ratio>` is used only when there
    /// is no natural one.
    pub fn used(&self, natural: Option<f32>) -> Option<f32> {
        self.used_ratio(natural).map(|r| r.value)
    }

    /// [`Self::used`], saying which box it relates: a `<ratio>` without
    /// `auto` the `box-sizing` box, a natural ratio and `auto <ratio>`'s the
    /// content box (css-sizing-4 §2; Chrome 155).
    pub fn used_ratio(&self, natural: Option<f32>) -> Option<UsedRatio> {
        match (self.auto, self.ratio, natural) {
            (false, Some(value), _) => Some(UsedRatio {
                value,
                box_sizing_box: true,
            }),
            (_, r, n) => n.or(r).map(|value| UsedRatio {
                value,
                box_sizing_box: false,
            }),
        }
    }
}

/// The aspect ratio a replaced element is laid out with
/// ([`AspectRatioValue::used_ratio`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsedRatio {
    /// Width / height.
    pub value: f32,
    /// A `<ratio>` declared without `auto`, which relates the sizes of the
    /// `box-sizing` box; otherwise the content box's.
    pub box_sizing_box: bool,
}
