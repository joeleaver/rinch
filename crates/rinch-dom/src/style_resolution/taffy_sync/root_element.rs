//! `<html>`'s style, and what of it belongs to the viewport.
//!
//! `<html>` has no box rinch lays out or paints from its style: its Taffy
//! style is set by hand (`fixed_root_taffy_style`, a viewport-sized flex
//! column), and paint and hit testing start at `<body>`, which stands for the
//! viewport as the page scroller. Its `computed_style` is still its cascaded
//! style (#3190), which its children inherit from, with two consequences
//! handled here:
//!
//! - **Its `overflow` is the viewport's** (CSS Overflow 3 §3.3, #3501). The
//!   values are kept in `ScrollState::root_overflow`, `<html>` stores
//!   `visible` as its own used value (the element a value propagates from
//!   uses `visible`), so no walk up the tree ever meets `<html>` as a scroll
//!   container or a clip, and `<body>` takes them
//!   ([`RinchDocument::apply_viewport_style`]).
//! - **Its `scroll-behavior`, `scrollbar-width`, `scrollbar-color` and
//!   `scroll-padding` are the viewport's too** (CSSOM View §12.1,
//!   css-scrollbars-1 §2 and §3, css-scroll-snap-1 §5.1; #3512), and
//!   `<body>`'s are not. They are kept in
//!   `ScrollState::root_scroll_style`, and `<body>` takes them in place of its
//!   own unless it is a scroll container of its own
//!   ([`RinchDocument::apply_viewport_style`]). `<html>` keeps them in its own
//!   style too: it is never a scroll container, and its children inherit
//!   `scrollbar-color` from it.
//! - **`display: none` on it hides the whole document** (#3500). The layout
//!   read-back zeroes a hidden subtree from `<html>` down
//!   (`read_layout_results`), so nothing is painted or hit; a change across
//!   `none` owes that read-back a layout, which nothing else would ask for,
//!   since `<html>`'s Taffy style never changes.

use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::computed_style::{
    ComputedStyle, DimensionValue, DisplayValue, OverflowValue, combine_scrollbar,
    declared_scrollbar,
};
use crate::node::RootScrollStyle;

/// What a restyle of `<html>` owes `<body>`, least to most
/// ([`RinchDocument::store_root_element_style`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum BodyResync {
    /// Nothing.
    #[default]
    None,
    /// A sync of its style: the viewport's `scroll-behavior`, scrollbar
    /// style or `scroll-padding` changed, which no box's geometry depends
    /// on.
    Style,
    /// A sync and a layout: the viewport's overflow changed, or `<html>`'s
    /// `display` crossed `none`.
    Layout,
}

impl RinchDocument {
    /// Store `<html>`'s style in its `computed_style`, as every other
    /// element's is assigned when it is synced (and shared as theirs are,
    /// `assign_shared_style`): Stylo's computed values for it, converted,
    /// with the adjustments that read its own declarations (`-webkit-box`
    /// and the rest, [`Self::apply_own_declarations`]; the root has no
    /// parent element, so the passes that inherit a value a `var()` left
    /// invalid have nothing to give it), and its `overflow` moved to the
    /// viewport, with the rest of what the viewport takes from it (the module
    /// doc). Called on each sync of a restyled `<html>`, which the pass
    /// reaches before its children: they inherit from what is stored here.
    ///
    /// Returns what `<body>` is owed: a sync and a layout when the viewport's
    /// overflow changed, which `<body>` takes, or `<html>`'s `display` crossed
    /// `none`; a sync alone when only the viewport's `scroll-behavior`,
    /// scrollbar style or `scroll-padding` changed.
    ///
    /// It used to be left at `ComputedStyle::default()` (#3190). That is not
    /// `<html>`'s style: its `text-indent` is `Zero` where Stylo's initial `0`
    /// converts to `Length(0.0)`, its `display` is `Flex`, and it ignores
    /// every declaration on `html`. Copied into `<body>` by the #2870 pass,
    /// the `Zero` reached every element, and each restyle that crossed the
    /// process-wide gate opening read it as a changed text input and
    /// re-shaped every text node (#3187).
    ///
    /// `<html>` never transitions or animates: both start in sync steps that
    /// `sync_node_to_taffy` returns before for it. So the style stored is
    /// the one the cascade gave it; a rules-only base, should it have one,
    /// is preferred as [`Self::cascade_inputs`] prefers it.
    pub(super) fn store_root_element_style(&mut self) -> BodyResync {
        let html_id = self.tree.html_id;
        let Some(html) = self.tree.nodes.get(html_id) else {
            return BodyResync::None;
        };
        let computed_values = match &html.base_style {
            Some(base) => base.style.clone(),
            None => {
                let data = html.stylo_element_data.borrow();
                let Some(primary) = data.as_ref().and_then(|d| d.styles.get_primary()) else {
                    return BodyResync::None;
                };
                primary.clone()
            }
        };
        let was_hidden = html.computed_style.display == DisplayValue::None;
        let mut style = ComputedStyle::from_stylo(&computed_values);
        self.apply_own_declarations(html_id, &computed_values, &mut style);
        self.resolve_normal_line(&computed_values, &mut style);
        let overflow = (style.overflow_x, style.overflow_y);
        style.overflow_x = OverflowValue::Visible;
        style.overflow_y = OverflowValue::Visible;
        let hidden_crossed = was_hidden != (style.display == DisplayValue::None);
        let overflow_moved =
            std::mem::replace(&mut self.tree.scroll.root_overflow, overflow) != overflow;
        let (scrollbar_width, scrollbar_color) = declared_scrollbar(&computed_values);
        let scroll_style = RootScrollStyle {
            scroll_behavior_smooth: style.scroll_behavior_smooth,
            scrollbar_width,
            scrollbar_color,
            scroll_padding: style.scroll_padding,
            scroll_snap_type: style.scroll_snap_type,
        };
        let scroll_style_moved =
            std::mem::replace(&mut self.tree.scroll.root_scroll_style, scroll_style)
                != scroll_style;
        self.assign_shared_style(html_id, style);
        if hidden_crossed || overflow_moved {
            BodyResync::Layout
        } else if scroll_style_moved {
            BodyResync::Style
        } else {
            BodyResync::None
        }
    }

    /// Give `<body>`'s `style` (converted from `computed_values`) what the
    /// viewport takes from `<html>`, as the page scroller: its overflow
    /// ([`Self::apply_viewport_overflow`]), and its `scroll-behavior`,
    /// `scrollbar-width` and `scrollbar-color` (#3512), `scroll-padding` and
    /// `scroll-snap-type` (#3630).
    /// `<body>`'s own values of those never reach the viewport in
    /// Chrome, so they are
    /// replaced, unless `<body>` keeps its own vertical overflow: then it is,
    /// in Chrome, a scroll container of its own whose bar and programmatic
    /// scrolls are its own, and rinch's `<body>` is that box.
    ///
    /// `scrollbar-width` and `scrollbar-color` are `<html>`'s real properties
    /// where they are not `auto`, and `<body>`'s `--rinch-scrollbar-*`
    /// otherwise, which it inherits from `<html>` unless it declares its own
    /// (`values::scrollbar`).
    ///
    /// One style per box: a `<body>` that keeps only its horizontal overflow
    /// (no `height` or `max-height`) takes `<html>`'s values for both bars,
    /// where Chrome would draw its horizontal bar with its own.
    pub(super) fn apply_viewport_style(
        &self,
        computed_values: &ComputedValues,
        style: &mut ComputedStyle,
    ) {
        if self.apply_viewport_overflow(computed_values, style) {
            return;
        }
        let root = self.tree.scroll.root_scroll_style;
        style.scroll_behavior_smooth = root.scroll_behavior_smooth;
        style.scroll_padding = root.scroll_padding;
        style.scroll_snap_type = root.scroll_snap_type;
        (style.scrollbar_width, style.scrollbar_color) = combine_scrollbar(
            (root.scrollbar_width, root.scrollbar_color),
            computed_values,
        );
    }

    /// Give `<body>`'s `style` (converted from `computed_values`) the
    /// viewport's overflow when `<html>`'s propagates to the viewport: when
    /// `<html>` is rendered and its overflow is not `visible` on both axes
    /// (CSS Overflow 3 §3.3). `visible` there means `auto` and `clip` means
    /// `hidden`, as on any viewport.
    ///
    /// Otherwise `<body>`'s own overflow is the viewport's, as before: the UA
    /// sheet's `overflow-y: auto` stands for the viewport's default.
    ///
    /// `<body>` keeps its own overflow where it is, in Chrome, a scroll
    /// container of its own inside the viewport that can scroll: rinch's
    /// `<body>` is that box as well as the viewport's. It is one when the
    /// **author** declares a non-`visible` overflow on either axis (the UA
    /// sheet's `overflow-y: auto` stands for the viewport's and is not the
    /// author's; Stylo turns the other axis's `visible` into `auto`). It is as
    /// wide as the viewport, so it keeps its horizontal overflow; but its
    /// height is its content's unless the author sets `height` or
    /// `max-height`, so only then does it keep its vertical one. So:
    ///
    /// - `html { overflow: hidden }` stops the page scrolling, as in Chrome,
    ///   and so does it with `body { overflow-x: hidden }` or `body {
    ///   overflow-y: auto }`: the body grows to its content there, and cuts
    ///   nothing vertically.
    /// - `html { overflow: hidden } body { overflow: auto; height: 100% }`
    ///   scrolls the body, in Chrome and here.
    /// - `html { overflow: auto } body { overflow: hidden }` scrolls the page,
    ///   as in Chrome: the body's clip cuts nothing vertically.
    ///
    /// Returns whether `<body>` keeps its own vertical overflow, as a scroll
    /// container of its own.
    fn apply_viewport_overflow(
        &self,
        computed_values: &ComputedValues,
        style: &mut ComputedStyle,
    ) -> bool {
        let (x, y) = self.tree.scroll.root_overflow;
        if x == OverflowValue::Visible && y == OverflowValue::Visible {
            return false;
        }
        let html_rendered = self
            .tree
            .nodes
            .get(self.tree.html_id)
            .is_some_and(|html| html.computed_style.display != DisplayValue::None);
        if !html_rendered {
            return false;
        }
        let (author_x, author_y) = author_declared_axes(computed_values, &self.tree.guard.read());
        let own_scroller = author_x || author_y;
        let height_bounded =
            style.height != DimensionValue::Auto || style.max_height != DimensionValue::Auto;
        if !own_scroller {
            style.overflow_x = on_viewport(x);
        }
        let keeps_own_y = own_scroller && height_bounded;
        if !keeps_own_y {
            style.overflow_y = on_viewport(y);
        }
        keeps_own_y
    }
}

/// An overflow value as the viewport uses it: `visible` is `auto` and `clip`
/// is `hidden` (CSS Overflow 3 §3.3).
fn on_viewport(value: OverflowValue) -> OverflowValue {
    match value {
        OverflowValue::Visible => OverflowValue::Auto,
        OverflowValue::Clip => OverflowValue::Hidden,
        other => other,
    }
}

/// Whether the declaration of `overflow-x`, and of `overflow-y`, that wins
/// the cascade on the element itself is an author's (an author style sheet,
/// an inline style, an animation) that makes it a scroll container: a
/// keyword other than `visible`. A UA sheet's value is not the author's, and
/// neither is a CSS-wide keyword (`initial`, `unset`, `revert`…), which
/// lands on `visible` or on a value that is not the author's. The declared
/// value decides, not the computed one: Stylo computes an author's `visible`
/// as `auto` when the other axis is not `visible`. Each axis's winner is
/// found in Stylo's own order, as [`crate::own_declaration::own_winner`]
/// walks it: the rule nodes from the most to the least important, and in a
/// block the later declaration first, each at its node's importance.
fn author_declared_axes(
    computed_values: &ComputedValues,
    guard: &style::shared_lock::SharedRwLockReadGuard,
) -> (bool, bool) {
    use style::properties::{LonghandId, PropertyDeclaration, PropertyDeclarationId};
    use style::values::computed::Overflow;
    let scrolls = |value: &Overflow| *value != Overflow::Visible;
    let (mut x, mut y) = (None, None);
    for node in computed_values.rules().self_and_ancestors() {
        let Some(source) = node.style_source() else {
            continue;
        };
        let important = node.importance().important();
        let author = node.cascade_level().origin().is_author_origin();
        let block = source.read(guard);
        for (decl, importance) in block.declaration_importance_iter().rev() {
            if importance.important() != important {
                continue;
            }
            // A CSS-wide keyword (or any non-keyword form) is not a
            // scroll container the author asked for.
            let makes_scroller = match decl {
                PropertyDeclaration::OverflowX(value) | PropertyDeclaration::OverflowY(value) => {
                    author && scrolls(value)
                }
                _ => false,
            };
            match decl.id() {
                PropertyDeclarationId::Longhand(LonghandId::OverflowX) => {
                    x.get_or_insert(makes_scroller);
                }
                PropertyDeclarationId::Longhand(LonghandId::OverflowY) => {
                    y.get_or_insert(makes_scroller);
                }
                _ => {}
            }
        }
        if x.is_some() && y.is_some() {
            break;
        }
    }
    (x.unwrap_or(false), y.unwrap_or(false))
}
