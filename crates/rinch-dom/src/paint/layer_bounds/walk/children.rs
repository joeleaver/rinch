//! The child descent of [`Walk::node`]: every child `paint_node` would descend
//! into, with the clip scope each is found in.

use peniko::kurbo::Affine;

use super::Walk;
use crate::node::{Node, RawNodeId};
use crate::paint::layer_bounds::Extent;

impl Walk<'_> {
    /// [`Self::children`] with [`Self::clipper_below_cb`] updated for this node
    /// and restored afterwards — the walk's half of `Collector::descend`.
    ///
    /// Three answers, and the order of the arms is the whole of it:
    ///
    /// - **The root: `false`, unless an absolute inside escapes a clip.** The
    ///   root of this walk is the stacking context that collects the sequence
    ///   its absolutes are entries of. An absolute whose containing block is
    ///   above the root escapes the root's own clip and the clips paint has
    ///   open around the root that belong to that block's descendants: paint
    ///   lifts them around its entry (#2815). So the flag starts `true` when
    ///   the root is not that block, holds such an absolute
    ///   (`holds_escaping_absolute`) and either clips itself or has such a
    ///   clip open around it (`open_clips_an_absolute_escapes`).
    /// - **A node that establishes a containing block: `false`.** `cb_depth` is
    ///   counted *after* that node's own clip is pushed, so its clip is in the
    ///   chain and nothing is escaped yet.
    /// - **A node that clips and does not: `true`**, and it stays true for the
    ///   rest of the descent until a containing block clears it.
    pub(super) fn scoped_children(
        &mut self,
        node: &Node,
        offset_x: f64,
        offset_y: f64,
        transform: Affine,
        depth: u32,
        is_root: bool,
    ) -> Extent {
        let outer = self.clipper_below_cb;
        let outer_fixed = self.clipper_below_fixed_cb;
        let contains = (
            node.establishes_abs_containing_block(),
            node.establishes_fixed_containing_block(),
        );
        // The root's own clip, and the clips paint has open around it, are
        // escaped by an absolute inside whose containing block is above the
        // root (#2815). Asked of the cull only, the one caller that reads
        // these flags, and only once an absolute is known to be there.
        let root_escaped = is_root
            && self.absolutes_escape_clips
            && crate::paint::holds_escaping_absolute(self.tree, node.id)
            && (node.clips_overflow()
                || crate::paint::open_clips_an_absolute_escapes(self.tree, node.id));
        self.clipper_below_cb = if is_root {
            root_escaped && !contains.0
        } else if contains.0 {
            false
        } else {
            outer || node.clips_overflow()
        };
        self.clipper_below_fixed_cb = if is_root {
            root_escaped && !contains.1
        } else if contains.1 {
            false
        } else {
            outer_fixed || node.clips_overflow()
        };
        let uncontained = (self.uncontained, self.uncontained_fixed);
        if !is_root {
            self.uncontained &= !contains.0;
            self.uncontained_fixed &= !contains.1;
        } else if self.for_damage {
            let clips = node.clips_overflow();
            self.uncontained = !(contains.0 && self.root_contained.0);
            self.uncontained_fixed = !(contains.1 && self.root_contained.1);
            self.clipper_below_cb = clips && self.uncontained;
            self.clipper_below_fixed_cb = clips && self.uncontained_fixed;
        }
        let extent = self.children(node, offset_x, offset_y, transform, depth);
        self.clipper_below_cb = outer;
        self.clipper_below_fixed_cb = outer_fixed;
        (self.uncontained, self.uncontained_fixed) = uncontained;
        extent
    }

    /// Every child `paint_node` would descend into, at the offsets it would use.
    fn children(
        &mut self,
        node: &Node,
        offset_x: f64,
        offset_y: f64,
        transform: Affine,
        depth: u32,
    ) -> Extent {
        let mut acc = Extent::Nothing;

        // An inline formatting context root paints its inline-block children
        // from the inline layout, at the *content*-box origin, and skips them in
        // its ordinary child walk (`already_drawn_inline`). Reproducing that
        // split matters for more than a padding's worth of offset: an
        // inline-block nested inside a `<span>` is positioned by the IFC that
        // owns it, not by the span, and the ordinary walk never reaches it at
        // all — the span itself is skipped as already drawn.
        let ifc_root = node.text_layout.is_some();

        // The box tree, not the element tree (#566).
        for &child_id in crate::RinchDocument::box_tree_children(&self.tree.nodes, node.id).iter() {
            let Some(child) = self.tree.get_live(child_id) else {
                continue;
            };
            if ifc_root && child.ifc_root == Some(node.id) && !child.creates_stacking_context() {
                continue;
            }
            // An atomic inline that is a stacking context is placed from its
            // IFC root's content box, wherever in the line it stands (#3982).
            let (dx, dy) = crate::paint::ifc_content_box_offset(self.tree, child);
            acc = acc.union(self.node(
                child_id,
                offset_x + dx as f64 * self.scale,
                offset_y + dy as f64 * self.scale,
                transform,
                false,
                depth + 1,
            ));
            // Only `Escapes` may stop the loop — see [`Extent::is_final`].
            if acc.is_final() {
                return acc;
            }
        }

        // The inline boxes, if this IFC has any — and most have none.
        //
        // The gate is worth its own paragraph, because walking a Parley layout
        // to find out is not cheap: `lines()` materialises a `Line` per line,
        // and on a 181-node subtree where 80 of the nodes were a div holding a
        // two-line label, doing it unconditionally was four fifths of the whole
        // walk (16.6us against 3.9us) to find no inline boxes at all. So ask
        // the cheap question first. `ifc/` pushes an inline box in exactly
        // one place, for a child that is an **atomic inline**
        // (`DisplayMode::is_atomic_inline` — `inline-block`, `inline-flex` or
        // `inline-grid`; #595, #607), and it
        // records every inline child it was told about in `child_positions` —
        // text runs and `<span>`s included. Scanning that list for an
        // atomic inline is a handful of slab lookups, and it is `false` for
        // every IFC that is only text.
        let has_inline_boxes = |inline: &crate::node::InlineLayout| {
            inline.child_positions.iter().any(|(id, _)| {
                self.tree
                    .get(*id)
                    .is_none_or(|n| n.display_mode.is_atomic_inline())
            })
        };
        if let Some(inline) = node.text_layout.as_ref().filter(|l| has_inline_boxes(l)) {
            let (off_x, off_y) = crate::paint::ifc_root_content_origin(node);
            let content_x = offset_x + off_x as f64 * self.scale;
            let content_y = offset_y + off_y as f64 * self.scale;
            for line in inline.layout.lines() {
                // Lines are charged to the same budget as nodes: a very long
                // article inside a translucent element is a walk like any other.
                //
                // `Escapes` for the same reason as the guard at the top of
                // `node` — this is the same give-up, and the lines not looked at
                // may hold an inline-block whose subtree holds a fixed box. (Not
                // a fixed box *directly*: Stylo blockifies an out-of-flow box,
                // so one is never an inline item. The route is one level down,
                // and `an_unvisited_inline_line_may_hide_a_fixed_box` walks it.)
                if self.budget == 0 {
                    return Extent::Escapes;
                }
                self.budget -= 1;
                for item in line.items() {
                    let parley::layout::PositionedLayoutItem::InlineBox(positioned) = item else {
                        continue;
                    };
                    if crate::ifc::is_edge_box(positioned.id) {
                        continue;
                    }
                    acc = acc.union(self.node(
                        positioned.id as RawNodeId,
                        content_x,
                        content_y,
                        transform,
                        false,
                        depth + 1,
                    ));
                    if acc.is_final() {
                        return acc;
                    }
                }
            }
        }

        acc
    }
}
