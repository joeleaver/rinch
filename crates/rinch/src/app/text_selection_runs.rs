//! A selection's runs: the part of each selectable root between its two
//! ends, in document order ([`TextSelection::runs`]), and the line offsets
//! of the roots inside a root.

use std::collections::HashMap;

use super::text_selection_order::{floats_in, outer_roots};
use super::text_selection_roots::root_len;
use super::text_selection_text::RootsCache;
use super::*;

impl TextSelection {
    /// A selection collapsed at `offset` in `ifc_node_id`.
    pub(crate) fn at(ifc_node_id: u64, offset: usize) -> Self {
        Self {
            ifc_node_id,
            anchor_offset: offset,
            focus_node: ifc_node_id,
            focus_offset: offset,
            painted: Vec::new(),
            cache: None,
            painted_generation: u64::MAX,
            press: (0.0, 0.0),
            dragged: false,
            anchor_side: EndSide::default(),
            focus_side: EndSide::default(),
            unit: None,
            goal_x: None,
            page: false,
        }
    }

    /// Whether it selects anything.
    pub(crate) fn is_empty(&self) -> bool {
        self.ifc_node_id == self.focus_node && self.anchor_offset == self.focus_offset
    }

    /// The document's selectable roots for this layout, built when there
    /// are none or they are stale.
    pub(crate) fn cache(&mut self, tree: &rinch_dom::NodeTree) -> &RootsCache {
        if !self.cache.as_ref().is_some_and(|c| c.current(tree)) {
            self.cache = Some(Box::new(RootsCache::build(tree)));
        }
        self.cache.as_deref().expect("built just now")
    }

    /// Each root the selection covers, in document order, with the part of
    /// its text (byte offsets, clamped to it) it covers. Its two ends are put
    /// in order where they stand (`text_selection_order::before`): a root in
    /// another's lines (an `inline-block` in a paragraph) stands where its
    /// box stands in that root's text, not after it as root order has it.
    /// So a root holding an end is covered from (or to) where the root
    /// holding that end stands in it, and a root in the lines of a root
    /// holding an end is covered when the selection reaches past where it
    /// stands (#2245), as the copy takes it.
    pub(crate) fn runs(&mut self, tree: &rinch_dom::NodeTree) -> Vec<(u64, usize, usize)> {
        use super::text_selection_order::root_node;
        let (a, f, ao, fo) = (
            self.ifc_node_id,
            self.focus_node,
            self.anchor_offset,
            self.focus_offset,
        );
        let (a_side, f_side) = (self.anchor_side, self.focus_side);
        let len = |id: u64| root_len(tree, id);
        if a == f {
            let (lo, hi) = order(ao.min(len(a)), fo.min(len(a)));
            return vec![(a, lo, hi)];
        }
        let cache = self.cache(tree);
        let (Some(&ia), Some(&if_)) = (cache.index.get(&a), cache.index.get(&f)) else {
            return vec![(a, ao, ao)];
        };
        // Where each node in a root's lines stands in its text, one pass per
        // root asked about (a paragraph of many inline-blocks is walked once,
        // not once per box: review of #2949).
        let mut lines = Lines::default();
        // Whether root `inner` stands in root `outer`'s lines, and where.
        let mut stands = |outer: u64, inner: u64| -> Option<usize> {
            if outer == inner {
                return None;
            }
            lines.of(tree, outer).get(&root_node(tree, inner)).copied()
        };
        // The ends in order where they stand (as `text_selection_order::before`).
        let (ao_, fo_) = (ao.min(len(a)), fo.min(len(f)));
        let f_first = match (stands(f, a), stands(a, f)) {
            // The anchor's root stands in the focus's lines: the focus is
            // first when it is at or before where that root stands.
            (Some(at), _) => fo_ <= at,
            // The focus's root stands in the anchor's: before the anchor.
            (None, Some(at)) => at < ao_,
            (None, None) => if_ < ia,
        };
        let ((first, start, s_side), (last, end, e_side)) = if f_first {
            ((f, fo, f_side), (a, ao, a_side))
        } else {
            ((a, ao, a_side), (f, fo, f_side))
        };
        let (i0, i1) = if f_first { (if_, ia) } else { (ia, if_) };
        // The roots that need a look at where they stand: those holding an
        // end, and those in the lines of a root holding an end (a root's
        // nested roots follow it in root order). Every other root between
        // the two ends in root order is covered whole.
        let mut looked: Vec<usize> = Vec::new();
        for (end_root, i) in [(first, i0), (last, i1)] {
            looked.extend(
                outer_roots(tree, end_root)
                    .into_iter()
                    .filter_map(|r| cache.index.get(&r).copied()),
            );
            looked.extend(
                (i + 1..cache.roots.len())
                    .take_while(|&k| stands(end_root, cache.roots[k]).is_some()),
            );
        }
        let checked: std::collections::HashSet<usize> = looked.iter().copied().collect();
        let mut picked: Vec<usize> = looked;
        picked.extend((i0.min(i1)..=i0.max(i1)).filter(|k| !checked.contains(k)));
        picked.sort_unstable();
        picked.dedup();
        let mut out = Vec::new();
        for k in picked {
            super::text_selection_copy::work(1);
            let r = cache.roots[k];
            let has = cache.content[k];
            if !(has || r == a || r == f) {
                continue;
            }
            let (lo, hi) = if checked.contains(&k) || r == first || r == last {
                // Where the root holding an end stands in `r`, when `r`
                // holds it, and where `r` stands in an end's root.
                let (holds_first, holds_last) = (stands(r, first), stands(r, last));
                let after_start = r == first
                    || holds_first.is_some()
                    || match stands(first, r) {
                        Some(at) => {
                            let takes = if floats_in(tree, first, r) {
                                s_side.takes_floats
                            } else {
                                !s_side.after_inline
                            };
                            at > start || (at == start && takes)
                        }
                        None => i0 < k,
                    };
                let before_end = r == last
                    || holds_last.is_some()
                    || match stands(last, r) {
                        Some(at) => {
                            let takes = if floats_in(tree, last, r) {
                                e_side.takes_floats
                            } else {
                                e_side.after_inline
                            };
                            at < end || (at == end && takes)
                        }
                        None => k < i1,
                    };
                if !(after_start && before_end) {
                    continue;
                }
                let lo = if r == first {
                    start
                } else {
                    holds_first.unwrap_or(0)
                };
                let hi = if r == last {
                    end
                } else {
                    holds_last.unwrap_or_else(|| len(r))
                };
                (lo.min(len(r)), hi.min(len(r)))
            } else {
                (0, len(r))
            };
            out.push((r, lo, hi.max(lo)));
        }
        out
    }

    /// Whether `(node, offset)` comes before the anchor in the document.
    pub(super) fn before_anchor(
        &mut self,
        tree: &rinch_dom::NodeTree,
        node: u64,
        offset: usize,
    ) -> bool {
        super::text_selection_order::before(
            tree,
            (node, offset),
            (self.ifc_node_id, self.anchor_offset),
        )
    }
}

/// Where each node in a root's lines stands in the root's text (after the
/// last of its text before the node, as `text_selection_order::box_offset`
/// has it), worked out once per root in one walk of its lines.
#[derive(Default)]
struct Lines {
    of: HashMap<u64, HashMap<u64, usize>>,
}

impl Lines {
    fn of(&mut self, tree: &rinch_dom::NodeTree, root: u64) -> &HashMap<u64, usize> {
        self.of
            .entry(root)
            .or_insert_with(|| line_offsets(tree, root))
    }
}

/// Every node in root `root`'s lines (its children's subtrees, an
/// anonymous box's run members'), each with where it stands in the root's
/// text. Empty for a text leaf, which holds nothing.
pub(crate) fn line_offsets(tree: &rinch_dom::NodeTree, root: u64) -> HashMap<u64, usize> {
    let mut out = HashMap::new();
    let Some(n) = tree.get(root) else {
        return out;
    };
    let Some(layout) = n.text_layout.as_ref() else {
        return out;
    };
    let mut ends: HashMap<u64, usize> = HashMap::new();
    for r in &layout.text_ranges {
        super::text_selection_copy::work(1);
        let e = ends.entry(r.node_id).or_insert(r.flat_end);
        *e = (*e).max(r.flat_end);
    }
    let mut stack: Vec<u64> = if n.is_anonymous_block_box {
        n.run_members.iter().rev().copied().collect()
    } else {
        n.children.iter().rev().copied().collect()
    };
    let mut at = 0;
    while let Some(id) = stack.pop() {
        super::text_selection_copy::work(1);
        out.insert(id, at);
        if let Some(&e) = ends.get(&id) {
            at = at.max(e);
        }
        if let Some(c) = tree.get(id) {
            stack.extend(c.children.iter().rev().copied());
        }
    }
    out
}

fn order(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}
