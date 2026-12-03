//! Text drawn in another colour than the brush it was shaped with (#679).

use peniko::color::{AlphaColor, Srgb};

use crate::node::{Node, NodeTree, RawNodeId};

/// What a stretch of text is drawn in instead of the brush it was shaped
/// with (#679).
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Recolour {
    /// The colour its element computes now; `None` keeps the layout's brush.
    pub(super) color: Option<AlphaColor<Srgb>>,
    /// Whether its underline is in the text's colour (`currentcolor`) and so
    /// takes `color` too, rather than a declared `text-decoration-color`.
    pub(super) underline: bool,
    /// The same for its line-through.
    pub(super) strikethrough: bool,
}

impl Recolour {
    pub(super) const KEEP: Self = Self {
        color: None,
        underline: false,
        strikethrough: false,
    };
}

/// Which of an IFC's laid-out text is no longer the colour it was shaped in,
/// and what colour it is now (#679).
///
/// A Parley layout carries each run's colour as a brush, fixed when the text
/// was shaped. The cascade drops the layout when a colour changes, but a
/// transition or animation frame writes `computed_style` with no cascade, and
/// re-shaping a paragraph for every frame of a fade would be the wrong price
/// for a change that moves no glyph. So paint asks each text range for its
/// colour again ([`crate::ifc::text_color`], the function the build recorded
/// [`crate::node::IfcTextRange::color`] with) and draws the ranges that
/// answer differently in the new one — the #904 rule for a text leaf, per
/// range. Like visibility ([`TextMask`](super::mask::TextMask)) that is per element and not per
/// Parley run.
///
/// Bytes no range covers were shaped in the root's own colour and follow
/// that. The "…" of a `text-overflow: ellipsis` cut is drawn apart, in the
/// root's colour as it is now (#1100).
pub(in crate::paint) struct LiveColours {
    /// `(start, end, recolour)` per text range, in layout byte offsets.
    ranges: Vec<(usize, usize, Recolour)>,
    /// The answer for bytes no range covers.
    default: Recolour,
}

impl LiveColours {
    /// `None` when every range still computes the colour it was shaped in,
    /// which is the fast path: the painter then draws the layout's brushes.
    pub(super) fn for_ifc(
        tree: &NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root: &Node,
    ) -> Option<Self> {
        let root_now = crate::ifc::root_text_color(&root.computed_style);
        let now = |r: &crate::node::IfcTextRange| crate::ifc::text_color(&tree.nodes, r.node_id);
        if root_now == inline_layout.root_color
            && inline_layout
                .text_ranges
                .iter()
                .all(|r| r.is_br || now(r) == r.color)
        {
            return None;
        }
        // The last element a run's decoration colour can come from: the
        // root, or for an anonymous box the container its text belongs to.
        let stop = if root.is_anonymous_block_box {
            root.parent.unwrap_or(root.id)
        } else {
            root.id
        };
        let recolour = |from: RawNodeId, color: AlphaColor<Srgb>| {
            let (underline, strikethrough) = decorations_follow_color(tree, from, stop);
            Recolour {
                color: Some(color),
                underline,
                strikethrough,
            }
        };
        let mut ranges: Vec<(usize, usize, Recolour)> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let color = now(r);
                let recolour = match tree.get(r.node_id).and_then(|t| t.parent) {
                    Some(element) if color != r.color => recolour(element, color),
                    _ => Recolour::KEEP,
                };
                (r.flat_start, r.flat_end, recolour)
            })
            .collect();
        ranges.sort_by_key(|&(s, _, _)| s);
        let default = if root_now == inline_layout.root_color {
            Recolour::KEEP
        } else {
            recolour(root.id, root_now)
        };
        Some(Self { ranges, default })
    }

    /// The recolour of the cluster starting at layout byte `byte`.
    pub(super) fn at(&self, byte: usize) -> Recolour {
        let i = self.ranges.partition_point(|&(_, e, _)| e <= byte);
        match self.ranges.get(i) {
            Some(&(s, _, r)) if s <= byte => r,
            _ => self.default,
        }
    }
}

/// Whether the underline and the line-through of text in element `from` are
/// drawn in the text's own colour: `(underline, line-through)`.
///
/// The build pushes a decoration brush only for an element that declares a
/// `text-decoration-color` (`inline_style_props`; a wavy element's is its
/// squiggle's and not an underline's), a span inherits the one around it, and
/// Parley falls back to the text brush where none was pushed. So a decoration
/// is `currentcolor` exactly when no element from `from` up to `stop` — the
/// last one whose style the layout was built from — declares one.
fn decorations_follow_color(tree: &NodeTree, from: RawNodeId, stop: RawNodeId) -> (bool, bool) {
    let (mut underline, mut strikethrough) = (true, true);
    let mut cur = Some(from);
    while let Some(node) = cur.and_then(|id| tree.get(id)) {
        let decoration = &node.computed_style.text_decoration;
        if decoration.color.is_some() {
            strikethrough = false;
            if !decoration.is_wavy_underline() {
                underline = false;
            }
        }
        if node.id == stop || !(underline || strikethrough) {
            break;
        }
        cur = node.parent;
    }
    (underline, strikethrough)
}

/// One value per glyph of a glyph run, looked up by the byte its cluster starts
/// at (`bytes`, a slice of
/// [`PaintLine::glyph_bytes`](super::paint_text::PaintLine::glyph_bytes)), or
/// `None` when every glyph answers `keep`: a glyph carries no byte of its own,
/// and a mask, a `vertical-align` span (#724) or a live colour (#679) is by
/// byte.
pub(super) fn per_glyph<T: Copy + PartialEq>(
    bytes: &[usize],
    at: impl Fn(usize) -> T,
    keep: T,
) -> Option<Vec<T>> {
    let first = bytes.iter().position(|&b| at(b) != keep)?;
    let mut out = vec![keep; first];
    out.extend(bytes[first..].iter().map(|&b| at(b)));
    Some(out)
}
