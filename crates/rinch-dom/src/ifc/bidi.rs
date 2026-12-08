//! Direction and `unicode-bidi`: an element's direction and the bidi controls an inline or block
//! contributes.

use super::*;

/// Whether an element's own direction is left to right.
pub(crate) fn element_is_ltr(node: &Node) -> bool {
    node.stylo_element_data
        .borrow()
        .as_ref()
        .and_then(|d| d.styles.get_primary().map(|p| p.writing_mode.is_bidi_ltr()))
        .unwrap_or(true)
}

/// An element's `unicode-bidi` and whether its `direction` is `ltr`, from its
/// Stylo style; `normal` and `ltr` for a node without one (an anonymous box).
pub(crate) fn unicode_bidi_of(node: &Node) -> (style::computed_values::unicode_bidi::T, bool) {
    use style::computed_values::unicode_bidi::T as U;
    node.stylo_element_data
        .borrow()
        .as_ref()
        .and_then(|d| d.styles.get_primary())
        .map_or((U::Normal, true), |p| {
            (p.get_text().unicode_bidi, p.writing_mode.is_bidi_ltr())
        })
}

/// The bidi control characters an inline element's `unicode-bidi` puts
/// around its content (css-writing-modes-3 §2.4.2, "bidi control codes
/// injection"): `(before, after)`, or `None` for `normal` (#2588). parley's
/// bidi analysis reads them like any text, and an inline box among them takes
/// part as the object replacement character it stands for, so the element's
/// content is embedded, isolated or overridden in its paragraph as in Chrome.
/// Each is zero-width and owns no DOM text: its flat bytes lie between the
/// text ranges around it, as a `<wbr>`'s do ([`IfcText::push_bidi_control`]).
pub(super) fn inline_bidi_controls(node: &Node) -> Option<(&'static str, &'static str)> {
    use style::computed_values::unicode_bidi::T as U;
    let (bidi, ltr) = unicode_bidi_of(node);
    Some(match (bidi, ltr) {
        (U::Normal, _) => return None,
        // LRE / RLE … PDF
        (U::Embed, true) => ("\u{202a}", "\u{202c}"),
        (U::Embed, false) => ("\u{202b}", "\u{202c}"),
        // LRI / RLI … PDI
        (U::Isolate, true) => ("\u{2066}", "\u{2069}"),
        (U::Isolate, false) => ("\u{2067}", "\u{2069}"),
        // LRO / RLO … PDF
        (U::BidiOverride, true) => ("\u{202d}", "\u{202c}"),
        (U::BidiOverride, false) => ("\u{202e}", "\u{202c}"),
        // An isolate outside, an override inside.
        (U::IsolateOverride, true) => ("\u{2066}\u{202d}", "\u{202c}\u{2069}"),
        (U::IsolateOverride, false) => ("\u{2067}\u{202e}", "\u{202c}\u{2069}"),
        // FSI … PDI: the direction is the content's first strong character's.
        (U::Plaintext, _) => ("\u{2068}", "\u{2069}"),
    })
}

/// The base direction of the paragraph a block container lays out, and the
/// override around all its content (#2594, #2588). CSS gives a paragraph its
/// block's `direction` (css-writing-modes-3 §2.4), so a `ltr` block's
/// paragraph is left to right even when it starts with Hebrew or Arabic, not
/// parley's first-strong default (UAX #9 P2/P3); only `unicode-bidi:
/// plaintext` takes the direction from the text. `bidi-override` and
/// `isolate-override` on a block container override "an anonymous inline
/// element box that surrounds all of its content": LRO / RLO … PDF.
pub(super) fn block_bidi(
    nodes: &crate::node_slab::NodeSlab,
    root_id: RawNodeId,
) -> (parley::BaseDirection, Option<(&'static str, &'static str)>) {
    use style::computed_values::unicode_bidi::T as U;
    // An anonymous block has no `unicode-bidi` of its own (`normal`), and
    // the `direction` it inherits.
    let bidi = nodes
        .get(root_id)
        .map_or(U::Normal, |n| unicode_bidi_of(n).0);
    let ltr = css_direction_is_ltr(nodes, root_id);
    let base = match (bidi, ltr) {
        (U::Plaintext, _) => parley::BaseDirection::Auto,
        (_, true) => parley::BaseDirection::Ltr,
        (_, false) => parley::BaseDirection::Rtl,
    };
    let overrides = match (bidi, ltr) {
        (U::BidiOverride | U::IsolateOverride, true) => Some(("\u{202d}", "\u{202c}")),
        (U::BidiOverride | U::IsolateOverride, false) => Some(("\u{202e}", "\u{202c}")),
        _ => None,
    };
    (base, overrides)
}
