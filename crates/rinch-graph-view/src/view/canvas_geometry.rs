//! [`GraphView`]'s geometry for the canvas: hit-testing ports, edges and
//! rectangles, and the candidates a pending wire may connect to.

use std::collections::{BTreeSet, HashSet};

use rinch_core::untracked;
use rinch_graph_core::{EdgeId, NodeId, Point, PortDir, PortId, Rect, check_connect};

use super::GraphView;
use crate::geometry::{Flow, distance_to_edge};

impl<N: Clone + 'static, P: Clone + 'static, E: Clone + 'static> GraphView<N, P, E> {
    // ---- geometry used by the canvas -----------------------------------

    /// Where a port's wire attaches, in graph space. Tracked: the node's
    /// position and the port's measured offset.
    pub fn port_point(&self, port: PortId) -> Option<Point> {
        let (node, dir) = {
            let inner = self.i();
            let state = inner.state.borrow();
            let p = state.graph().port(port)?;
            (p.node, p.dir)
        };
        let rect = self.node_rect(node)?;
        let slot = self.i().ports.borrow().get(&port).copied();
        let measured = match slot {
            Some(s) => s.offset.try_get().flatten(),
            None => {
                // Not mounted yet, or never placed: hear when it is.
                self.i().mounts.get();
                None
            }
        };
        if let Some(off) = measured {
            return Some(Point::new(rect.x + off.x, rect.y + off.y));
        }
        // Not placed by the node body: the middle of the side the flow says.
        let flow = self.i().config.borrow().flow;
        Some(match (flow, dir) {
            (Flow::LeftToRight, PortDir::In) => Point::new(rect.x, rect.y + rect.height / 2.0),
            (Flow::LeftToRight, PortDir::Out) => {
                Point::new(rect.right(), rect.y + rect.height / 2.0)
            }
            (Flow::TopToBottom, PortDir::In) => Point::new(rect.x + rect.width / 2.0, rect.y),
            (Flow::TopToBottom, PortDir::Out) => {
                Point::new(rect.x + rect.width / 2.0, rect.bottom())
            }
        })
    }

    /// An edge's two ends, in graph space. Tracked.
    pub fn edge_points(&self, edge: EdgeId) -> Option<(Point, Point)> {
        let (from, to) = {
            let inner = self.i();
            let state = inner.state.borrow();
            let e = state.graph().edge(edge)?;
            (e.from, e.to)
        };
        Some((self.port_point(from)?, self.port_point(to)?))
    }

    /// The edge nearest `p` (graph space) within `tolerance` graph units.
    pub fn edge_at(&self, p: Point, tolerance: f32) -> Option<EdgeId> {
        untracked(|| {
            let cfg = self.i().config.borrow().clone();
            let ids = self.i().edge_ids.get();
            ids.into_iter()
                .filter_map(|e| {
                    let (a, b) = self.edge_points(e)?;
                    let d = distance_to_edge(p, a, b, cfg.edge_shape, cfg.flow);
                    (d <= tolerance).then_some((e, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(e, _)| e)
        })
    }

    /// The port nearest `p` (graph space) within `radius` graph units among
    /// `candidates`.
    pub(crate) fn port_near(
        &self,
        p: Point,
        radius: f32,
        candidates: &HashSet<PortId>,
    ) -> Option<PortId> {
        untracked(|| {
            candidates
                .iter()
                .filter_map(|port| {
                    let q = self.port_point(*port)?;
                    let d = ((q.x - p.x).powi(2) + (q.y - p.y).powi(2)).sqrt();
                    (d <= radius).then_some((*port, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                .map(|(port, _)| port)
        })
    }

    /// Every port the rules would let `from` connect to.
    pub(crate) fn candidates_for(&self, from: PortId) -> HashSet<PortId> {
        let inner = self.i();
        let state = inner.state.borrow();
        let g = state.graph();
        g.ports()
            .filter(|p| check_connect(g, &*self.i().rules, from, p.id).is_ok())
            .map(|p| p.id)
            .collect()
    }

    /// Nodes whose rectangles meet `rect` (graph space).
    pub(crate) fn nodes_in(&self, rect: Rect) -> BTreeSet<NodeId> {
        untracked(|| {
            self.i()
                .node_ids
                .get()
                .into_iter()
                .filter(|n| self.node_rect(*n).is_some_and(|r| r.intersects(&rect)))
                .collect()
        })
    }
}
