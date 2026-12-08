//! Wrap queries over an IFC: wrap-anywhere, pre spaces, nowrap seams and IFC ancestors.

use super::*;

impl RinchDocument {
    /// Whether anything in an IFC may soft-wrap: the root itself (between its
    /// own text and its atomic inlines alike), an element holding some text
    /// run inside it (#1212), or one of its atomic inlines (`boxes`), however
    /// deep (#1238: a `normal` span of
    /// inline-blocks breaks between them, and a span that closes between
    /// two boxes lends them its opportunity, [`WrapSeams`]). `false` only for
    /// a `nowrap`/`pre` root none of whose content is in a wrapping element.
    pub(crate) fn wraps_anywhere(
        nodes: &crate::node_slab::NodeSlab,
        root_id: RawNodeId,
        text_ranges: &[crate::node::IfcTextRange],
        boxes: &[RawNodeId],
    ) -> bool {
        let wraps = |id: RawNodeId| {
            nodes.get(id).is_some_and(|n| {
                Self::text_wrap_mode(&n.computed_style) == parley::style::TextWrapMode::Wrap
            })
        };
        wraps(root_id)
            || text_ranges
                .iter()
                .filter(|r| !r.is_br)
                .any(|r| Self::ancestors_in_ifc(nodes, root_id, r.node_id).any(wraps))
            || boxes
                .iter()
                .any(|&b| Self::ancestors_in_ifc(nodes, root_id, b).any(wraps))
    }

    /// Where a text node whose spaces collapsed away entirely stands right
    /// after text whose element closes into the collapsed node's (#1243,
    /// review of #1897): `<span>dd </span> <span pre>…` — the root's space
    /// collapsed after the span's. Chrome 155 breaks before the `pre` spaces
    /// there as it does after a run of spaces across two text nodes; not
    /// when the collapsed space is in the same element as the text before
    /// it (`dd ` and ` ` as two text nodes of one element), in a sibling
    /// element that opens there (`dd <span> </span><span pre>`), or after a
    /// comment. Sorted flat bytes.
    pub(super) fn collapsed_after_close(
        nodes: &crate::node_slab::NodeSlab,
        root_id: RawNodeId,
        text_ranges: &[crate::node::IfcTextRange],
    ) -> Vec<usize> {
        let parent = |id: RawNodeId| nodes.get(id).and_then(|n| n.parent);
        let mut out = Vec::new();
        let mut prev: Option<&crate::node::IfcTextRange> = None;
        for r in text_ranges.iter().filter(|r| !r.is_br) {
            if r.flat_end > r.flat_start {
                prev = Some(r);
                continue;
            }
            let collapsed_space = nodes
                .get(r.node_id)
                .and_then(|n| n.text_content())
                .is_some_and(|t| !t.is_empty());
            let Some(before) = prev.filter(|p| p.flat_end == r.flat_start) else {
                continue;
            };
            let (Some(into), Some(from)) = (parent(r.node_id), parent(before.node_id)) else {
                continue;
            };
            // `into` is a proper ancestor of the element the text before it is
            // in: that element closes there.
            let closes = into != from
                && std::iter::successors(parent(from), |&id| {
                    (id != root_id).then(|| parent(id)).flatten()
                })
                .chain(std::iter::once(root_id))
                .any(|id| id == into);
            if collapsed_space && closes {
                out.push(r.flat_start);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether some text of a `pre` element (`pre`, the `white-space` ranges
    /// of [`UnhungSpaces::pre`]) holds a space or tab (#1243).
    pub(super) fn any_pre_space(
        nodes: &crate::node_slab::NodeSlab,
        text_ranges: &[crate::node::IfcTextRange],
        pre: &[std::ops::Range<usize>],
    ) -> bool {
        !pre.is_empty()
            && text_ranges
                .iter()
                .filter(|r| !r.is_br && r.flat_end > r.flat_start && in_ranges(pre, r.flat_start))
                .any(|r| {
                    nodes
                        .get(r.node_id)
                        .and_then(|n| n.text_content())
                        .is_some_and(|t| t.contains([' ', '\t']))
                })
    }

    /// The flat bytes where a text run whose element does not wrap (`nowrap`,
    /// `pre`) ends right before another text run, and some element from the
    /// first run's up to the nearest that holds both wraps ([`wraps_between`]):
    /// the opportunity there is that element's, so the characters on either
    /// side decide it (CSS Text 3 §5.1; #2390: `<span pre>abc-</span>123`
    /// breaks after `-` in Chrome 156). parley takes a break's wrap mode from
    /// the text before it, so it has none there.
    pub(super) fn nowrap_text_seams(
        nodes: &crate::node_slab::NodeSlab,
        root_id: RawNodeId,
        text_ranges: &[crate::node::IfcTextRange],
    ) -> Vec<usize> {
        let nowrap = |text: RawNodeId| {
            nodes
                .get(text)
                .and_then(|t| t.parent)
                .and_then(|el| nodes.get(el))
                .is_some_and(|el| {
                    Self::text_wrap_mode(&el.computed_style) != parley::style::TextWrapMode::Wrap
                })
        };
        let mut runs = text_ranges
            .iter()
            .filter(|r| !r.is_br && r.flat_end > r.flat_start);
        let mut out = Vec::new();
        let Some(mut prev) = runs.next() else {
            return out;
        };
        for r in runs {
            if prev.flat_end == r.flat_start
                && nowrap(prev.node_id)
                && wraps_between(nodes, root_id, prev.node_id, r.node_id)
            {
                out.push(prev.flat_end);
            }
            prev = r;
        }
        out
    }

    /// Whether some element holding content of an IFC — its root, the
    /// element of a text run, or an element holding one of its atomic
    /// inlines (`boxes`) — does not wrap (#1238).
    pub(super) fn any_nowrap_element(
        nodes: &crate::node_slab::NodeSlab,
        root_id: RawNodeId,
        text_ranges: &[crate::node::IfcTextRange],
        boxes: &[RawNodeId],
    ) -> bool {
        let nowrap = |id: RawNodeId| {
            nodes.get(id).is_some_and(|n| {
                Self::text_wrap_mode(&n.computed_style) != parley::style::TextWrapMode::Wrap
            })
        };
        nowrap(root_id)
            || text_ranges
                .iter()
                .filter(|r| !r.is_br)
                .any(|r| Self::ancestors_in_ifc(nodes, root_id, r.node_id).any(nowrap))
            || boxes
                .iter()
                .any(|&b| Self::ancestors_in_ifc(nodes, root_id, b).any(nowrap))
    }

    /// The elements from `node`'s parent up to, not including, the IFC root.
    fn ancestors_in_ifc(
        nodes: &crate::node_slab::NodeSlab,
        root_id: RawNodeId,
        node: RawNodeId,
    ) -> impl Iterator<Item = RawNodeId> + '_ {
        std::iter::successors(nodes.get(node).and_then(|n| n.parent), |&id| {
            nodes.get(id).and_then(|n| n.parent)
        })
        .take_while(move |&id| id != root_id)
    }
}
