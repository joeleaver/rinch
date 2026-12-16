//! [`PositionCache`]: [`compute_absolute_position_and_transform`] and
//! [`painted_border_box`] for many nodes of one tree, each node placed once
//! from its box-tree parent's place (#3693).
//!
//! Each of those functions walks the node's whole ancestor chain, so asking
//! them for N nodes of a tree D deep costs N·D steps. The cache walks up only
//! to the first ancestor it has placed, then places the chain top-down, the
//! way [`compute_absolute_position_and_transform`]'s transformed path does:
//! asking for N nodes costs one step per distinct node on their chains.
//!
//! The answers are the same boxes and transforms, summed in top-down order.
//! The untransformed fast path sums the same terms bottom-up, so the two can
//! differ in the last bits of a fractional offset; anything that compares
//! one cache answer with another must take both from a cache.
//!
//! A cache answers for the tree as it was when the node was first placed:
//! [`PositionCache::clear`] it once the tree changes.

use super::*;

/// What a placed node hands on: its painted origin and composed transform.
#[derive(Debug, Clone, Copy)]
struct Placed {
    x: f64,
    y: f64,
    transform: Affine,
}

/// Painted origins and transforms of one tree's nodes, each computed once,
/// from its box-tree parent's. See the module docs.
#[derive(Debug)]
pub struct PositionCache {
    scale: f64,
    placed: HashMap<RawNodeId, Placed>,
    /// Nodes placed since the cache was made or last took its steps.
    steps: u64,
    /// The chain being placed, kept for its room (a fixed box's chain, which
    /// places the body first, gives the body's walk a fresh one).
    chain: Vec<RawNodeId>,
}

impl PositionCache {
    /// An empty cache answering in the DPI scale `scale` (`1.0` for layout
    /// pixels), as the functions it stands for take it.
    pub fn new(scale: f64) -> Self {
        Self {
            scale,
            placed: HashMap::new(),
            steps: 0,
            chain: Vec::new(),
        }
    }

    /// Whether no node is placed.
    pub fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }

    /// Forget every place: the tree changed.
    pub fn clear(&mut self) {
        self.placed.clear();
    }

    /// How many nodes were placed since the last call (or since the cache was
    /// made): each is one step from its box-tree parent's place.
    pub fn take_steps(&mut self) -> u64 {
        std::mem::take(&mut self.steps)
    }

    /// [`compute_absolute_position_and_transform`] for `node_id`.
    pub fn position_and_transform(
        &mut self,
        tree: &NodeTree,
        node_id: RawNodeId,
    ) -> (f64, f64, Affine) {
        if tree.get(node_id).is_none() {
            return (0.0, 0.0, Affine::IDENTITY);
        }
        let p = self.place(tree, node_id);
        (p.x, p.y, p.transform)
    }

    /// [`painted_border_box`] for `node_id`.
    pub fn painted_border_box(&mut self, tree: &NodeTree, node_id: RawNodeId) -> Rect {
        let scale = self.scale;
        if tree
            .get(node_id)
            .is_some_and(|n| n.is_flowed_inline_element())
            && let Some((host, rect)) =
                crate::out_of_flow::inline_element_painted_host_rect(tree, node_id, scale)
        {
            let (hx, hy, t) = self.position_and_transform(tree, host);
            let (x, y, w, h) = rect_through(hx, hy, t, rect);
            return Rect::new(x, y, x + w, y + h);
        }
        let (x, y, transform) = self.position_and_transform(tree, node_id);
        let (w, h) = tree.get(node_id).map_or((0.0, 0.0), |node| {
            (
                node.layout.width as f64 * scale,
                node.layout.height as f64 * scale,
            )
        });
        transform.transform_rect_bbox(Rect::new(x, y, x + w, y + h))
    }

    /// `id`'s place (a live node): from the nearest placed ancestor on its
    /// chain, or from the chain's root, which is where
    /// [`position_and_transform_in`] starts too: a `position: fixed` box
    /// (under the body's transform), the body, or the topmost live box.
    fn place(&mut self, tree: &NodeTree, id: RawNodeId) -> Placed {
        if let Some(&p) = self.placed.get(&id) {
            return p;
        }
        let mut chain = std::mem::take(&mut self.chain);
        chain.clear();
        let mut from = None;
        let mut cur = id;
        while let Some(node) = tree.get_live(cur) {
            chain.push(cur);
            if node.box_position() == PositionValue::Fixed || cur == tree.body_id {
                break;
            }
            let Some(up) = node
                .box_tree_parent()
                .filter(|&p| tree.get_live(p).is_some())
            else {
                break;
            };
            if let Some(&p) = self.placed.get(&up) {
                from = Some((up, p));
                break;
            }
            cur = up;
        }
        let scale = self.scale;
        let (mut off_x, mut off_y, mut transform) = match from {
            Some((up, p)) => {
                let (sx, sy) = tree.get_live(up).map_or((0.0, 0.0), |n| n.scroll_offset);
                (p.x - sx * scale, p.y - sy * scale, p.transform)
            }
            None => {
                // A hoisted fixed box paints under the body's transform,
                // unless it is the body.
                let top = *chain.last().expect("a live node");
                let fixed = tree
                    .get_live(top)
                    .is_some_and(|n| n.box_position() == PositionValue::Fixed);
                let seed = if fixed && top != tree.body_id && tree.get(tree.body_id).is_some() {
                    self.place(tree, tree.body_id).transform
                } else {
                    Affine::IDENTITY
                };
                (0.0, 0.0, seed)
            }
        };
        let mut placed = Placed {
            x: 0.0,
            y: 0.0,
            transform,
        };
        for &n in chain.iter().rev() {
            let node = tree.get_live(n).expect("pushed live");
            let (x, y) = painted_origin_step(tree, node, off_x, off_y, scale, Frame::Current);
            transform = compose_transform_step(node, x, y, scale, transform, Frame::Current);
            placed = Placed { x, y, transform };
            self.placed.insert(n, placed);
            self.steps += 1;
            off_x = x - node.scroll_offset.0 * scale;
            off_y = y - node.scroll_offset.1 * scale;
        }
        self.chain = chain;
        placed
    }
}

#[cfg(test)]
#[path = "position_cache_tests.rs"]
mod tests;
