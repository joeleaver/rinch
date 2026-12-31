//! Mounting the per-node, per-port and per-edge signals as the canvas renders
//! items, and syncing them from the model after each change.

use std::rc::Rc;

use rinch_core::{ElementBounds, Signal, batch, untracked};
use rinch_graph_core::{EdgeId, NodeId, Point, PortId, Selection, Size, Step};

use super::{EdgeSlot, GraphView, NodeSlot, PortSlot};

impl<N: Clone + 'static, P: Clone + 'static, E: Clone + 'static> GraphView<N, P, E> {
    // ---- mounting (called by the canvas inside item renders) -----------

    /// Create a node's signals under the current owner (the node frame) and
    /// register them. Removed again when the frame unmounts.
    pub(crate) fn mount_node(
        &self,
        node: NodeId,
        frame: Signal<ElementBounds>,
    ) -> Option<NodeSlot> {
        let (pos, selected) = {
            let inner = self.i();
            let state = inner.state.borrow();
            let pos = state.graph().node(node)?.pos;
            (pos, state.selection().nodes.contains(&node))
        };
        let slot = NodeSlot {
            pos: Signal::new(pos),
            selected: Signal::new(selected),
            rev: Signal::new(0),
            size: Signal::new(Size::default()),
        };
        self.i().nodes.borrow_mut().insert(node, slot);
        self.i().mounts.update(|m| *m += 1);
        self.i().frames.borrow_mut().insert(node, frame);
        let weak = Rc::downgrade(&self.i());
        rinch_core::reactive::on_cleanup(move || {
            if let Some(inner) = weak.upgrade() {
                let mut nodes = inner.nodes.borrow_mut();
                if nodes
                    .get(&node)
                    .is_some_and(|s| s.pos.identity() == slot.pos.identity())
                {
                    nodes.remove(&node);
                    inner.frames.borrow_mut().remove(&node);
                }
            }
        });
        Some(slot)
    }

    pub(crate) fn mount_port(&self, port: PortId) -> PortSlot {
        let slot = PortSlot {
            offset: Signal::new(None),
            rev: Signal::new(0),
        };
        self.i().ports.borrow_mut().insert(port, slot);
        self.i().mounts.update(|m| *m += 1);
        let weak = Rc::downgrade(&self.i());
        rinch_core::reactive::on_cleanup(move || {
            if let Some(inner) = weak.upgrade() {
                let mut ports = inner.ports.borrow_mut();
                if ports
                    .get(&port)
                    .is_some_and(|s| s.offset.identity() == slot.offset.identity())
                {
                    ports.remove(&port);
                }
            }
        });
        slot
    }

    pub(crate) fn mount_edge(&self, edge: EdgeId) -> EdgeSlot {
        let selected = untracked(|| self.i().state.borrow().selection().edges.contains(&edge));
        let slot = EdgeSlot {
            selected: Signal::new(selected),
        };
        self.i().edges.borrow_mut().insert(edge, slot);
        let weak = Rc::downgrade(&self.i());
        rinch_core::reactive::on_cleanup(move || {
            if let Some(inner) = weak.upgrade() {
                let mut edges = inner.edges.borrow_mut();
                if edges
                    .get(&edge)
                    .is_some_and(|s| s.selected.identity() == slot.selected.identity())
                {
                    edges.remove(&edge);
                }
            }
        });
        slot
    }

    pub(crate) fn node_slot(&self, node: NodeId) -> Option<NodeSlot> {
        self.i().nodes.borrow().get(&node).copied()
    }

    /// Commit a finished node drag: one undo step from the model positions to
    /// the live ones in the slots.
    pub(crate) fn commit_drag(&self, nodes: &[NodeId]) {
        self.i().dragging.set(false);
        let moves: Vec<(NodeId, Point)> = nodes
            .iter()
            .filter_map(|n| {
                let pos = untracked(|| self.node_slot(*n)?.pos.try_get())?;
                let model = self.i().state.borrow().graph().node(*n)?.pos;
                (pos != model).then_some((*n, pos))
            })
            .collect();
        if !moves.is_empty() {
            let _ = self.edit(|tx| tx.move_nodes(moves));
        }
    }

    /// Put dragged nodes back where the model has them (a cancelled drag).
    pub(crate) fn revert_drag(&self, nodes: &[NodeId]) {
        self.i().dragging.set(false);
        batch(|| {
            for n in nodes {
                let model = self.i().state.borrow().graph().node(*n).map(|n| n.pos);
                if let (Some(slot), Some(pos)) = (self.node_slot(*n), model) {
                    slot.pos.set_if_changed(pos);
                }
            }
        });
    }

    // ---- syncing the signals from the model ----------------------------

    /// Mirror whatever the state applied since the last sync into the signals.
    pub(crate) fn sync(&self) {
        let mut nodes_changed = false;
        let mut edges_changed = false;
        let mut moved: Vec<NodeId> = Vec::new();
        let mut node_revs: Vec<NodeId> = Vec::new();
        let mut port_revs: Vec<PortId> = Vec::new();
        let (selection, history, node_ids, edge_ids, positions) = {
            let inner = self.i();
            let mut state = inner.state.borrow_mut();
            let steps = state.take_applied();
            let selection_changed = state.take_selection_changed();
            if steps.is_empty() && !selection_changed {
                return;
            }
            if !steps.is_empty() {
                self.graph_touched();
            }
            let mut owners = inner.port_owner.borrow_mut();
            for step in &steps {
                match step {
                    Step::InsertNode { node, .. } => {
                        nodes_changed = true;
                        for p in &node.ports {
                            owners.insert(*p, node.id);
                        }
                    }
                    Step::RemoveNode(_) => nodes_changed = true,
                    Step::InsertPort { port, .. } => {
                        owners.insert(port.id, port.node);
                        node_revs.push(port.node);
                    }
                    Step::RemovePort(port) => {
                        if let Some(n) = owners.get(port) {
                            node_revs.push(*n);
                        }
                    }
                    Step::MoveNodes(m) => moved.extend(m.iter().map(|(n, _)| *n)),
                    Step::SetNodeData(n, _) => node_revs.push(*n),
                    Step::SetPortData(p, _) => port_revs.push(*p),
                    Step::InsertEdge(_) | Step::RemoveEdge(_) => edges_changed = true,
                    Step::SetEdgeData(..) => {}
                }
            }
            let g = state.graph();
            let positions: Vec<(NodeId, Point)> = moved
                .iter()
                .filter_map(|n| Some((*n, g.node(*n)?.pos)))
                .collect();
            (
                state.selection().clone(),
                (state.can_undo(), state.can_redo()),
                nodes_changed.then(|| g.node_ids().collect::<Vec<_>>()),
                (edges_changed || nodes_changed).then(|| g.edge_ids().collect::<Vec<_>>()),
                positions,
            )
        };

        batch(|| {
            if let Some(ids) = node_ids {
                self.i().node_ids.set_if_changed(ids);
            }
            if let Some(ids) = edge_ids {
                self.i().edge_ids.set_if_changed(ids);
            }
            for (n, pos) in positions {
                if let Some(slot) = self.node_slot(n) {
                    slot.pos.set_if_changed(pos);
                }
            }
            for n in node_revs {
                if let Some(slot) = self.node_slot(n) {
                    slot.rev.update(|r| *r += 1);
                }
            }
            for p in port_revs {
                let slot = self.i().ports.borrow().get(&p).copied();
                if let Some(slot) = slot {
                    slot.rev.update(|r| *r += 1);
                }
            }
            self.apply_selection(selection);
            self.i().history.set_if_changed(history);
            self.i().revision.update(|r| *r += 1);
        });
    }

    pub(super) fn apply_selection(&self, selection: Selection) {
        let old = untracked(|| self.i().selection.get());
        if old == selection {
            return;
        }
        for n in old.nodes.symmetric_difference(&selection.nodes) {
            if let Some(slot) = self.node_slot(*n) {
                slot.selected.set_if_changed(selection.nodes.contains(n));
            }
        }
        for e in old.edges.symmetric_difference(&selection.edges) {
            if let Some(slot) = self.i().edges.borrow().get(e).copied() {
                slot.selected.set_if_changed(selection.edges.contains(e));
            }
        }
        self.i().selection.set(selection);
    }
}
