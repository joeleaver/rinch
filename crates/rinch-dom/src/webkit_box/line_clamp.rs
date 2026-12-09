//! `-webkit-line-clamp` whose lines are in the clamp's block children
//! (#2581): resolved after the lines are built.

use crate::computed_style::{ComputedStyle, DisplayValue};
use crate::node::{Node, RawNodeId};

/// Where a block line clamp ends (#2581): the IFC root holding its last
/// line, which of the root's lines that is, whether anything follows it, and
/// the boxes from the clamp down to the root's parent.
struct ClampEnd {
    root: RawNodeId,
    line: usize,
    more: bool,
    path: Vec<RawNodeId>,
}

/// Whether `node` lays its lines out in the block formatting context of its
/// parent, so a clamp around it counts them: an in-flow block-level box
/// that starts no context of its own (Chrome 155: a `flow-root` child's
/// lines are not counted, an `inline-block`'s line is one line of its
/// parent's).
fn in_clamp_flow(node: &Node) -> bool {
    use crate::computed_style::OverflowValue;
    let cs = &node.computed_style;
    if node.is_anonymous_block_box {
        return true;
    }
    node.is_element()
        && matches!(cs.display, DisplayValue::Block | DisplayValue::ListItem)
        && !cs.flow_root
        && cs.table_part == crate::computed_style::TablePart::None
        && !node.is_out_of_flow()
        && !cs.float.is_floated()
        && matches!(cs.overflow_x, OverflowValue::Visible)
        && matches!(cs.overflow_y, OverflowValue::Visible)
}

/// The lines of an IFC root a clamp counts: none for a run of nothing but
/// collapsed white space between blocks, which has no line box (its layout
/// holds one empty line), however it is written.
fn counted_lines(il: &crate::node::InlineLayout) -> usize {
    if il.text_content.is_empty() && il.atomic_inlines().next().is_none() {
        0
    } else {
        il.layout.len()
    }
}

/// The border-box height of a box whose content box would be `content` tall,
/// held to its `min-height` and `max-height` (the minimum winning, as in
/// CSS); `insets` is its padding and border, top and bottom together. Only a
/// length bound is applied: a percentage one (or a `calc()` holding one)
/// counts as none here, though Taffy, which lays the box out, applies it.
fn min_max_height(cs: &ComputedStyle, content: f32, insets: f32) -> f32 {
    use crate::computed_style::DimensionValue as D;
    let length = |d: &D| match *d {
        D::Length(px) => Some(px),
        D::Calc { px, pct: 0.0 } => Some(px.max(0.0)),
        _ => None,
    };
    // The bounds as border-box heights.
    let border = |px: f32| {
        if cs.box_sizing_border_box {
            px.max(insets)
        } else {
            px + insets
        }
    };
    let mut height = content + insets;
    if let Some(max) = length(&cs.max_height) {
        height = height.min(border(max));
    }
    if let Some(min) = length(&cs.min_height) {
        height = height.max(border(min));
    }
    height
}

/// Whether `node`, a box-tree child, is in-flow content: anything that
/// follows a clamp's last line and so ends it in "…".
fn is_in_flow_box(node: &Node) -> bool {
    if node.is_anonymous_block_box {
        return node
            .text_layout
            .as_ref()
            .is_some_and(|il| counted_lines(il) > 0);
    }
    node.is_element()
        && !matches!(
            node.computed_style.display,
            DisplayValue::None | DisplayValue::Contents
        )
        && !node.is_out_of_flow()
        && !node.computed_style.float.is_floated()
}

/// Count the lines of `id`'s block children, in order, until the `n`th:
/// `seen` is how many came before. `path` holds the boxes from the clamp
/// down to `id`.
fn find_clamp_end(
    nodes: &crate::node_slab::NodeSlab,
    id: RawNodeId,
    n: usize,
    seen: &mut usize,
    path: &mut Vec<RawNodeId>,
) -> Option<ClampEnd> {
    path.push(id);
    let children = crate::RinchDocument::box_tree_children(nodes, id);
    for (i, &c) in children.iter().enumerate() {
        let Some(child) = nodes.get_live(c) else {
            continue;
        };
        if !in_clamp_flow(child) {
            continue;
        }
        let found = if let Some(il) = child.text_layout.as_ref() {
            let lines = counted_lines(il);
            if *seen + lines >= n {
                Some(ClampEnd {
                    root: c,
                    line: n - *seen,
                    more: lines > n - *seen,
                    path: path.clone(),
                })
            } else {
                *seen += lines;
                None
            }
        } else {
            find_clamp_end(nodes, c, n, seen, path)
        };
        if let Some(mut end) = found {
            // Anything in flow after the line, at any level, ends it in "…"
            // (Chrome 155: even an empty block of no height).
            end.more = end.more
                || children[i + 1..]
                    .iter()
                    .any(|&s| nodes.get_live(s).is_some_and(is_in_flow_box));
            return Some(end);
        }
    }
    path.pop();
    None
}

impl crate::RinchDocument {
    /// Resolve every `-webkit-line-clamp` whose lines are in its block
    /// children (#2581), from the lines just built; `true` when a box's
    /// clamp changed and the layout is owed another compute.
    ///
    /// Chrome 155 counts the lines of the clamp's block formatting context in
    /// order, through nested blocks (not into a box that starts a context of
    /// its own, `in_clamp_flow`). The IFC root holding the Nth line ends
    /// after it (`RareLayout::clamp_lines`, which `InlineLayout::line_clamp`
    /// carries), with the "…" on it when anything follows; every box from
    /// the clamp down to it ends right after the box it holds, its own
    /// padding and border after that and that box's margin dropped
    /// (`RareLayout::clamp_height`). What follows is laid out as it is, below.
    pub(crate) fn resolve_block_line_clamps(&mut self) -> bool {
        let tree = &mut self.tree;
        if tree.blocks.line_clamp_roots.is_empty() && tree.blocks.line_clamped.is_empty() {
            return false;
        }
        let nodes = &tree.nodes;
        // Both lists are kept across layouts and name nodes that can have
        // been freed since — and their slots handed to new nodes — so they are
        // read through the generation-checked lookups (#2748): a stale id
        // names nothing and drops out.
        tree.blocks.line_clamp_roots.retain(|&id| {
            nodes
                .get(id)
                .is_some_and(|n| n.computed_style.line_clamp.is_some())
        });
        let mut lines: Vec<(RawNodeId, (usize, bool))> = Vec::new();
        let mut heights: Vec<(RawNodeId, (f32, f32))> = Vec::new();
        for &clamp in &tree.blocks.line_clamp_roots {
            let node = &nodes[clamp];
            // One whose lines are its own is clamped by its own layout.
            if node.text_layout.is_some() {
                continue;
            }
            let n = node.computed_style.line_clamp.unwrap_or(0) as usize;
            if n == 0 {
                continue;
            }
            let Some(end) = find_clamp_end(nodes, clamp, n, &mut 0, &mut Vec::new()) else {
                continue;
            };
            lines.push((end.root, (end.line, end.more)));
            let insets = |id: RawNodeId| {
                tree.taffy
                    .taffy_of_node(id)
                    .and_then(|t| tree.taffy.layout(t).ok())
                    .map_or((0.0, 0.0), |l| {
                        (
                            l.padding.top + l.border.top,
                            l.padding.bottom + l.border.bottom,
                        )
                    })
            };
            let declared = |id: RawNodeId| {
                !matches!(
                    nodes[id].computed_style.height,
                    crate::computed_style::DimensionValue::Auto
                )
            };
            // The root's border box, ending after its last kept line.
            let root = &nodes[end.root];
            let mut bottom = if declared(end.root) {
                root.layout.y + root.layout.height
            } else {
                let il = root.text_layout.as_ref().expect("an IFC root");
                let last = il
                    .layout
                    .line_metrics(end.line - 1)
                    .map_or(il.layout.height(), |m| m.block_max_coord);
                let (top, bottom) = insets(end.root);
                root.layout.y + top + last + il.float_drop + bottom
            };
            for &id in end.path.iter().rev() {
                let (top, end_inset) = insets(id);
                let content = (bottom - top).max(0.0);
                let border_box = bottom + end_inset;
                let height = if declared(id) {
                    nodes[id].layout.height
                } else {
                    heights.push((id, (border_box, content)));
                    // Taffy holds the box to its `min-height` and
                    // `max-height`, so the box around it ends where this one
                    // does after that (#2581: a `max-height: 30px` wrapper
                    // around the clamped line).
                    min_max_height(&nodes[id].computed_style, content, top + end_inset)
                };
                bottom = nodes[id].layout.y + height;
            }
        }

        // Take back what no clamp gives now, and give what changed.
        let mut changed_roots: Vec<RawNodeId> = Vec::new();
        let mut changed_boxes: Vec<RawNodeId> = Vec::new();
        let old = std::mem::take(&mut tree.blocks.line_clamped);
        for id in old {
            let Some(node) = tree.nodes.get_mut(id) else {
                continue;
            };
            if node.rare_layout().clamp_lines.is_some() && !lines.iter().any(|&(r, _)| r == id) {
                node.set_rare_layout(|r| &mut r.clamp_lines, None);
                changed_roots.push(id);
            }
            if node.rare_layout().clamp_height.is_some() && !heights.iter().any(|&(b, _)| b == id) {
                node.set_rare_layout(|r| &mut r.clamp_height, None);
                changed_boxes.push(id);
            }
        }
        for &(id, value) in &lines {
            let node = &mut tree.nodes[id];
            if node.rare_layout().clamp_lines != Some(value) {
                node.set_rare_layout(|r| &mut r.clamp_lines, Some(value));
                changed_roots.push(id);
            }
            tree.blocks.line_clamped.push(id);
        }
        for &(id, (border_box, content)) in &heights {
            let node = &mut tree.nodes[id];
            let same = node.rare_layout().clamp_height.is_some_and(|(b, c)| {
                (b - border_box).abs() < 0.001 && (c - content).abs() < 0.001
            });
            if !same {
                node.set_rare_layout(|r| &mut r.clamp_height, Some((border_box, content)));
                changed_boxes.push(id);
            }
            tree.blocks.line_clamped.push(id);
        }
        let changed = !changed_roots.is_empty() || !changed_boxes.is_empty();
        for id in changed_roots {
            self.invalidate_ifc_root(id);
            self.mark_atomic_inline_dirty(id);
        }
        for id in changed_boxes {
            self.rewrite_taffy_style(id);
            self.mark_atomic_inline_dirty(id);
        }
        changed
    }
}
