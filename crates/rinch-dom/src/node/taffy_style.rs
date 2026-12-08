//! The Taffy styles rinch writes itself rather than converting a computed
//! style: a `display: contents` element's (and which nodes it belongs to),
//! `<body>`'s overrides, and the base style of each box no cascaded element
//! stands for (the document root and `<html>`, a never-rendered element, an
//! anonymous block box, a text leaf, a measure leaf). Each is the **one**
//! spelling of that base: the box's builder writes it, and the style check
//! (`RinchDocument::taffy_style_violations`) compares the stored style with it.

use super::{Node, NodeTree, RawNodeId};

/// The Taffy style of the document root and of `<html>`: a flex column the
/// size of the viewport, set once in [`NodeTree::new`] and never rebuilt from
/// a computed style (the cascade skips both nodes).
pub(crate) fn fixed_root_taffy_style() -> taffy::Style {
    taffy::Style {
        display: taffy::Display::Flex,
        flex_direction: taffy::FlexDirection::Column,
        size: taffy::Size {
            width: taffy::Dimension::percent(1.0),
            height: taffy::Dimension::percent(1.0),
        },
        ..Default::default()
    }
}

/// Whether `tag` names an element that is never rendered (`<style>`,
/// `<script>`, the head's elements): its box is [`hidden_taffy_style`] from
/// the moment it is made, whatever its computed style.
pub(crate) fn is_never_rendered_tag(tag: &str) -> bool {
    matches!(tag, "style" | "script" | "head" | "meta" | "link" | "title")
}

/// The Taffy style of an element that is never rendered
/// ([`is_never_rendered_tag`]): `Display::None` over every other field's
/// default. The same value as [`display_contents_taffy_style`].
pub(crate) fn hidden_taffy_style() -> taffy::Style {
    display_contents_taffy_style()
}

/// The base Taffy style of a text leaf (a text node Taffy lays out itself, in
/// a box that is not an IFC root): every field's default. Whether it is shown
/// in an item container is decided after the cascade, an override.
pub(crate) fn text_leaf_taffy_style() -> taffy::Style {
    taffy::Style::default()
}

/// The Taffy style of an IFC root's measure leaf: a block over every other
/// field's default.
pub(crate) fn measure_leaf_taffy_style() -> taffy::Style {
    taffy::Style {
        display: taffy::Display::Block,
        ..Default::default()
    }
}

/// The base Taffy style of an anonymous block box in `container` (the box's
/// `Node::parent`): a block, and in a legacy `-webkit-box` one
/// of its flex items with a `-webkit-box-flex` of 0 (#2581). Whether its run
/// is hidden (a blank run in a grid, #2443, or in a table) is decided after
/// it is built, an override.
pub(crate) fn anonymous_box_taffy_style(tree: &NodeTree, container: RawNodeId) -> taffy::Style {
    let mut style = taffy::Style {
        display: taffy::Display::Block,
        ..Default::default()
    };
    let container = &tree.nodes[container].computed_style;
    if container.webkit_box && container.line_clamp.is_none() {
        crate::computed_style::taffy_conversion::legacy_item_taffy_style(
            &mut style,
            0.0,
            container.webkit_box_vertical,
        );
    }
    style
}

/// The Taffy style of a `display: contents` wrapper: `Display::None` over
/// every other field's default.
///
/// **The one spelling of it.** `sync_display_contents` writes it when it
/// splices the wrapper's children into the nearest box-generating ancestor, and
/// every pass that rebuilds a Taffy style from `computed_style` and compares it
/// with the stored one must produce this same value for such a node — see
/// [`Node::taffy_style_owned_by_contents_splice`]. `ComputedStyle::to_taffy_style`
/// maps `contents` to `Display::Flex`, so a comparison that used it saw a
/// "display change" on every restyle of every wrapper, set `ifc_dirty`, and
/// turned a colour-only `:hover` over any `rsx!` reactive text into a
/// whole-document IFC setup pass and Taffy compute.
pub(crate) fn display_contents_taffy_style() -> taffy::Style {
    taffy::Style {
        display: taffy::Display::None,
        ..Default::default()
    }
}

/// The Taffy-style overrides `<body>` carries over what its computed style
/// says. The **one** copy: the cascade's sync and both tick re-syncs call it.
///
/// `<html>` is a fixed flex column the size of the viewport (its Taffy style
/// is set once, in [`NodeTree::new`](super::NodeTree::new), and never rebuilt from its computed
/// style) and `<body>` is the only child rinch gives it. So `<body>` grows to
/// fill the viewport (`flex-grow` is at least 1) and is as wide as it
/// (`width: 100%` of its border box, [`body_fills_with_its_border_box`]).
///
/// **And when nothing about `<body>`'s own height depends on its content, its
/// flex basis is `0`** (#1260). That is the UA sheet's `overflow-y: auto`
/// body — a scroll container, so its automatic minimum height is `0` — with
/// `height` and `flex-basis` both `auto` and `flex-shrink` above zero. A sole
/// flex item of a definite-height column that can both grow and shrink ends at
/// the column's height less its margins, clamped by its `min-height` and
/// `max-height`, whatever its basis — so the basis is not worth measuring, and
/// measuring it costs a whole `ComputeSize` pass over everything in `<body>`,
/// every compute in which anything inside it is dirty: for a 500-row flex
/// list, every row's cache probed a second time per edit. Any other `<body>`
/// (an author `overflow: visible`, `flex-basis`, `height` or
/// `flex-shrink: 0`) keeps the basis its style gives it.
/// `tests/it/block_flex_and_grid/body_flex_basis_tests.rs` pins the box. (A second in-flow child of
/// `<html>` — reachable only by appending to the raw `NodeTree::html_id` —
/// would share the column with `<body>` by basis, and there the fold would
/// change the split.)
/// As wide as `<html>` is the border box's width, as a browser's auto body
/// fills it: a `content-box` body given `width: 100%` would overflow the
/// viewport by its padding and border (#1278). So the body is made a border
/// box, with each of its own length sizes grown by its padding and border to
/// stay the content-box size it says (`padding: 20px; max-width: 600px` caps
/// the border box at 640, as in Chrome). Only where every one of them is a
/// length or `auto`: a percentage padding or size would need `calc()`, and
/// such a body stays `content-box`. (`width: stretch` sizes it the same way
/// but measures its whole content once more in every compute.)
fn body_fills_with_its_border_box(style: &mut taffy::Style) {
    use taffy::style::CompactLength;
    if style.box_sizing == taffy::BoxSizing::BorderBox {
        return;
    }
    let px = |raw: CompactLength| (raw.tag() == CompactLength::LENGTH_TAG).then(|| raw.value());
    let side = |p: taffy::LengthPercentage, b: taffy::LengthPercentage| {
        Some(px(p.into_raw())? + px(b.into_raw())?)
    };
    let (Some(l), Some(r), Some(t), Some(b)) = (
        side(style.padding.left, style.border.left),
        side(style.padding.right, style.border.right),
        side(style.padding.top, style.border.top),
        side(style.padding.bottom, style.border.bottom),
    ) else {
        return;
    };
    let grown = |d: taffy::Dimension, by: f32| -> Option<taffy::Dimension> {
        if d.is_auto() {
            Some(d)
        } else {
            px(d.into_raw()).map(|v| taffy::Dimension::length(v + by))
        }
    };
    let grown_limit = |d: taffy::LengthPercentageAuto, by: f32| {
        if d.is_auto() {
            Some(d)
        } else {
            px(d.into_raw()).map(|v| taffy::LengthPercentageAuto::length(v + by))
        }
    };
    let (Some(min_w), Some(max_w), Some(h), Some(min_h), Some(max_h)) = (
        grown_limit(style.min_size.width, l + r),
        grown_limit(style.max_size.width, l + r),
        grown(style.size.height, t + b),
        grown_limit(style.min_size.height, t + b),
        grown_limit(style.max_size.height, t + b),
    ) else {
        return;
    };
    style.min_size.width = min_w;
    style.max_size.width = max_w;
    style.size.height = h;
    style.min_size.height = min_h;
    style.max_size.height = max_h;
    style.box_sizing = taffy::BoxSizing::BorderBox;
}

pub(crate) fn body_taffy_overrides(style: &mut taffy::Style) {
    if style.flex_grow == 0.0 {
        style.flex_grow = 1.0;
    }
    if style.size.width == taffy::Dimension::auto() {
        style.size.width = taffy::Dimension::percent(1.0);
        body_fills_with_its_border_box(style);
    }
    if style.flex_basis == taffy::Dimension::auto()
        && style.size.height == taffy::Dimension::auto()
        // Below 1 a factor scales the free space it distributes (flexbox
        // §9.7.4c), so the basis would show through: `flex-grow: 0.5` over
        // short content, or `flex-shrink: 0.5` over tall content.
        && style.flex_grow >= 1.0
        && style.flex_shrink >= 1.0
        && style.overflow.y.is_scroll_container()
    {
        style.flex_basis = taffy::Dimension::length(0.0);
    }
}

impl Node {
    /// Whether this node's Taffy style belongs to `sync_display_contents`
    /// rather than to its computed style: an **author** element computing
    /// `display: contents`. Its Taffy style is
    /// [`display_contents_taffy_style`], and a pass rebuilding Taffy styles
    /// from computed values must use that, or it compares unlike with unlike.
    ///
    /// An anonymous block box can compute `contents` too (it inherits the
    /// value from a wrapper, [`ComputedStyle::for_anonymous_box`]), but it is a
    /// real box whose Taffy style `create_anonymous_block_boxes` owns, and
    /// `sync_display_contents` skips it — so it is excluded here by the same
    /// guard.
    ///
    /// [`ComputedStyle::for_anonymous_box`]: crate::computed_style::ComputedStyle::for_anonymous_box
    pub(crate) fn taffy_style_owned_by_contents_splice(&self) -> bool {
        self.computed_style.display == crate::computed_style::DisplayValue::Contents
            && !self.is_anonymous_block_box
    }
}
