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
//!   ([`RinchDocument::apply_viewport_overflow`]).
//! - **`display: none` on it hides the whole document** (#3500). The layout
//!   read-back zeroes a hidden subtree from `<html>` down
//!   (`read_layout_results`), so nothing is painted or hit; a change across
//!   `none` owes that read-back a layout, which nothing else would ask for,
//!   since `<html>`'s Taffy style never changes.

use style::properties::ComputedValues;

use crate::RinchDocument;
use crate::computed_style::{ComputedStyle, DisplayValue, OverflowValue};

impl RinchDocument {
    /// Store `<html>`'s style in its `computed_style`, as every other
    /// element's is assigned when it is synced (and shared as theirs are,
    /// `assign_shared_style`): Stylo's computed values for it, converted,
    /// with the adjustments that read its own declarations (`-webkit-box`
    /// and the rest, [`Self::apply_own_declarations`]; the root has no
    /// parent element, so the passes that inherit a value a `var()` left
    /// invalid have nothing to give it), and its `overflow` moved to the
    /// viewport (the module doc). Called on each sync of a restyled
    /// `<html>`, which the pass reaches before its children: they inherit
    /// from what is stored here.
    ///
    /// Returns whether `<body>` must be synced again and the document laid
    /// out: the viewport's overflow changed, which `<body>` takes, or
    /// `<html>`'s `display` crossed `none`.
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
    pub(super) fn store_root_element_style(&mut self) -> bool {
        let html_id = self.tree.html_id;
        let Some(html) = self.tree.nodes.get(html_id) else {
            return false;
        };
        let computed_values = match &html.base_style {
            Some(base) => base.clone(),
            None => {
                let data = html.stylo_element_data.borrow();
                let Some(primary) = data.as_ref().and_then(|d| d.styles.get_primary()) else {
                    return false;
                };
                primary.clone()
            }
        };
        let was_hidden = html.computed_style.display == DisplayValue::None;
        let mut style = ComputedStyle::from_stylo(&computed_values);
        self.apply_own_declarations(html_id, &computed_values, &mut style);
        let overflow = (style.overflow_x, style.overflow_y);
        style.overflow_x = OverflowValue::Visible;
        style.overflow_y = OverflowValue::Visible;
        let hidden_crossed = was_hidden != (style.display == DisplayValue::None);
        let overflow_moved =
            std::mem::replace(&mut self.tree.scroll.root_overflow, overflow) != overflow;
        self.assign_shared_style(html_id, style);
        hidden_crossed || overflow_moved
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
    /// `<body>` keeps an overflow the **author** declares on it that is not
    /// `visible`: in a browser `<body>` is then a scroll container of its own
    /// inside the viewport, and rinch's `<body>` is that box as well as the
    /// viewport's (`html { overflow: hidden } body { overflow: auto; height:
    /// 100% }` scrolls the body in Chrome, and here). The UA sheet's value is
    /// not the author's, so `html { overflow: hidden }` alone stops the page
    /// scrolling, as it does in Chrome.
    pub(super) fn apply_viewport_overflow(
        &self,
        computed_values: &ComputedValues,
        style: &mut ComputedStyle,
    ) {
        let (x, y) = self.tree.scroll.root_overflow;
        if x == OverflowValue::Visible && y == OverflowValue::Visible {
            return;
        }
        let html_rendered = self
            .tree
            .nodes
            .get(self.tree.html_id)
            .is_some_and(|html| html.computed_style.display != DisplayValue::None);
        if !html_rendered {
            return;
        }
        let own_scroller = (style.overflow_x != OverflowValue::Visible
            || style.overflow_y != OverflowValue::Visible)
            && author_declares_overflow(computed_values, &self.tree.guard.read());
        if own_scroller {
            return;
        }
        style.overflow_x = on_viewport(x);
        style.overflow_y = on_viewport(y);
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

/// Whether the declaration of `overflow-x` or `overflow-y` that wins the
/// cascade on the element itself is an author's (an author style sheet, an
/// inline style, an animation), not the UA sheet's. Stylo's own order, as
/// [`crate::own_declaration::own_winner`] walks it.
fn author_declares_overflow(
    computed_values: &ComputedValues,
    guard: &style::shared_lock::SharedRwLockReadGuard,
) -> bool {
    use style::properties::{LonghandId, PropertyDeclarationId};
    for node in computed_values.rules().self_and_ancestors() {
        let Some(source) = node.style_source() else {
            continue;
        };
        let important = node.importance().important();
        let declares =
            source
                .read(guard)
                .declaration_importance_iter()
                .any(|(decl, importance)| {
                    importance.important() == important
                        && matches!(
                            decl.id(),
                            PropertyDeclarationId::Longhand(
                                LonghandId::OverflowX | LonghandId::OverflowY
                            )
                        )
                });
        if declares {
            return node.cascade_level().origin().is_author_origin();
        }
    }
    false
}
