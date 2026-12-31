//! [`GraphView`]: the handle that owns a [`GraphState`] and mirrors it into
//! signals, so each node, port and edge on screen updates on its own.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rinch_core::{ElementBounds, Signal, batch, untracked};
use rinch_graph_core::{
    ConnectPlan, EdgeId, Graph, GraphError, GraphState, NodeId, Point, PortDir, PortId, Rect,
    Rules, Selection, Size, Tx, check_connect,
};

use crate::geometry::{EdgeShape, Flow, Viewport};

/// Canvas settings. Change them with [`GraphView::configure`].
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub flow: Flow,
    pub edge_shape: EdgeShape,
    /// Snap dragged nodes to a grid of this many graph units (0: off).
    pub snap: f32,
    pub min_zoom: f32,
    pub max_zoom: f32,
    /// How close (in screen pixels) a dropped wire must be to a port to
    /// connect to it.
    pub port_snap_radius: f32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            flow: Flow::LeftToRight,
            edge_shape: EdgeShape::Bezier,
            snap: 0.0,
            min_zoom: 0.2,
            max_zoom: 3.0,
            port_snap_radius: 24.0,
        }
    }
}

/// A wire being drawn from a port.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingWire {
    /// The port the drag started on.
    pub from: PortId,
    /// The pointer, in graph space.
    pub cursor: Point,
}

/// A port's role while a wire is being drawn, for styling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortHint {
    /// No wire is being drawn, or this port is not a candidate.
    Idle,
    /// The port the wire starts from.
    Source,
    /// The rules allow connecting here.
    Candidate,
    /// The wire would connect here if dropped now.
    Target,
}

/// One mounted node's signals. Created when its frame renders, owned by it.
#[derive(Clone, Copy)]
pub(crate) struct NodeSlot {
    pub pos: Signal<Point>,
    pub selected: Signal<bool>,
    /// Bumped when the node's data or port list changes.
    pub rev: Signal<u64>,
    /// The frame's size in graph units, as last measured.
    pub size: Signal<Size>,
}

#[derive(Clone, Copy)]
pub(crate) struct PortSlot {
    /// The port's centre relative to its node's origin, in graph units, once
    /// measured.
    pub offset: Signal<Option<Point>>,
    pub rev: Signal<u64>,
}

#[derive(Clone, Copy)]
pub(crate) struct EdgeSlot {
    pub selected: Signal<bool>,
}

/// Makes the data of a wire the user draws.
pub(crate) type NewEdge<N, P, E> = Box<dyn Fn(&Graph<N, P, E>, PortId, PortId) -> E>;

pub(crate) struct Inner<N: 'static, P: 'static, E: 'static> {
    pub state: RefCell<GraphState<N, P, E>>,
    pub rules: Box<dyn Rules<N, P, E>>,
    pub new_edge: NewEdge<N, P, E>,
    pub config: RefCell<Config>,
    pub config_sig: Signal<u64>,

    pub node_ids: Signal<Vec<NodeId>>,
    pub edge_ids: Signal<Vec<EdgeId>>,
    pub revision: Signal<u64>,
    /// Bumped whenever a node frame or port dot mounts, so geometry computed
    /// before it existed (an edge drawn before its nodes) is computed again.
    pub mounts: Signal<u64>,
    pub selection: Signal<Selection>,
    pub history: Signal<(bool, bool)>,
    pub viewport: Signal<Viewport>,
    /// The canvas element's size in screen pixels, set by the canvas.
    pub canvas_size: Signal<Size>,
    /// Whether the canvas's `fit_on_mount` still follows the canvas's size;
    /// shared with the frame it waits for.
    pub fit_open: RefCell<Rc<Cell<bool>>>,

    pub wire: Signal<Option<PendingWire>>,
    /// Ports the current wire may connect to (fixed for the whole drag).
    pub wire_candidates: Signal<Option<Rc<HashSet<PortId>>>>,
    pub wire_target: Signal<Option<PortId>>,
    pub marquee: Signal<Option<Rect>>,

    pub nodes: RefCell<HashMap<NodeId, NodeSlot>>,
    pub ports: RefCell<HashMap<PortId, PortSlot>>,
    pub edges: RefCell<HashMap<EdgeId, EdgeSlot>>,
    /// Each mounted node frame's on-screen box, for measuring its ports.
    pub frames: RefCell<HashMap<NodeId, Signal<ElementBounds>>>,
    /// The canvas element's on-screen box, set by the canvas.
    pub canvas_origin: RefCell<Option<Signal<ElementBounds>>>,
    pub connect_to_empty: RefCell<Option<crate::canvas::ConnectToEmpty>>,
    /// Which node each port is on, kept so a removed port's node can be found.
    pub port_owner: RefCell<HashMap<PortId, NodeId>>,
    /// Nodes being dragged right now: their positions are live in their slots
    /// and not yet in the model.
    pub dragging: Cell<bool>,
}

/// The handle behind a graph canvas: owns the [`GraphState`] and the app's
/// [`Rules`], applies edits, and keeps the canvas in step. Cheap to clone.
///
/// Create it inside a component (its signals belong to that component), hand
/// it to [`graph_canvas`](crate::graph_canvas), and use it from node bodies
/// and toolbars.
///
/// `Copy`, like [`Signal`]: the state lives in the reactive store and belongs
/// to the component that created the view, so closures capture it freely.
pub struct GraphView<N: 'static, P: 'static, E: 'static>(Signal<Rc<Inner<N, P, E>>>);

impl<N, P, E> Clone for GraphView<N, P, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<N, P, E> Copy for GraphView<N, P, E> {}

impl<N, P, E> GraphView<N, P, E> {
    /// The shared state. Untracked: holding the view subscribes to nothing.
    pub(crate) fn i(&self) -> Rc<Inner<N, P, E>> {
        untracked(|| self.0.with(Rc::clone))
    }
}

impl<N, P, E> std::fmt::Debug for GraphView<N, P, E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GraphView")
    }
}

impl<N: Clone + 'static, P: Clone + 'static, E: Clone + Default + 'static> GraphView<N, P, E> {
    /// A view over `state` under `rules`. Wires the user draws get
    /// `E::default()` as their data.
    pub fn new(state: GraphState<N, P, E>, rules: impl Rules<N, P, E> + 'static) -> Self {
        Self::with_edge_data(state, rules, |_, _, _| E::default())
    }
}

impl<N: Clone + 'static, P: Clone + 'static, E: Clone + 'static> GraphView<N, P, E> {
    /// A view whose drawn wires get their data from `new_edge(graph, from, to)`.
    pub fn with_edge_data(
        state: GraphState<N, P, E>,
        rules: impl Rules<N, P, E> + 'static,
        new_edge: impl Fn(&Graph<N, P, E>, PortId, PortId) -> E + 'static,
    ) -> Self {
        let node_ids = Signal::new(state.graph().node_ids().collect());
        let edge_ids = Signal::new(state.graph().edge_ids().collect());
        let history = Signal::new((state.can_undo(), state.can_redo()));
        let selection = Signal::new(state.selection().clone());
        let port_owner = state.graph().ports().map(|p| (p.id, p.node)).collect();
        GraphView(Signal::new(Rc::new(Inner {
            state: RefCell::new(state),
            rules: Box::new(rules),
            new_edge: Box::new(new_edge),
            config: RefCell::new(Config::default()),
            config_sig: Signal::new(0),
            node_ids,
            edge_ids,
            revision: Signal::new(0),
            mounts: Signal::new(0),
            selection,
            history,
            viewport: Signal::new(Viewport::default()),
            canvas_size: Signal::new(Size::default()),
            fit_open: RefCell::default(),
            wire: Signal::new(None),
            wire_candidates: Signal::new(None),
            wire_target: Signal::new(None),
            marquee: Signal::new(None),
            nodes: RefCell::new(HashMap::new()),
            ports: RefCell::new(HashMap::new()),
            edges: RefCell::new(HashMap::new()),
            port_owner: RefCell::new(port_owner),
            frames: RefCell::new(HashMap::new()),
            canvas_origin: RefCell::new(None),
            connect_to_empty: RefCell::new(None),
            dragging: Cell::new(false),
        })))
    }

    // ---- reading -------------------------------------------------------

    /// Read the graph. Tracked: a closure reading this re-runs on any change.
    pub fn graph<R>(&self, f: impl FnOnce(&Graph<N, P, E>) -> R) -> R {
        self.i().revision.get();
        f(self.i().state.borrow().graph())
    }

    /// Read the whole state (graph, selection, history) without tracking.
    pub fn with_state<R>(&self, f: impl FnOnce(&GraphState<N, P, E>) -> R) -> R {
        f(&self.i().state.borrow())
    }

    /// A node's data. Tracked per node: re-runs only when this node's data or
    /// port list changes.
    pub fn node_data(&self, node: NodeId) -> Option<N> {
        self.track_node(node);
        untracked(|| {
            self.i()
                .state
                .borrow()
                .graph()
                .node(node)
                .map(|n| n.data.clone())
        })
    }

    /// A node's ports facing `dir`, in display order. Tracked per node.
    pub fn node_ports(&self, node: NodeId, dir: PortDir) -> Vec<PortId> {
        self.track_node(node);
        self.i().state.borrow().graph().node_ports(node, dir)
    }

    /// A port's data. Tracked per port.
    pub fn port_data(&self, port: PortId) -> Option<P> {
        match self.i().ports.borrow().get(&port) {
            Some(slot) => {
                slot.rev.get();
            }
            None => {
                self.i().revision.get();
            }
        }
        self.i()
            .state
            .borrow()
            .graph()
            .port(port)
            .map(|p| p.data.clone())
    }

    fn track_node(&self, node: NodeId) {
        let slot = self.i().nodes.borrow().get(&node).copied();
        match slot {
            Some(slot) => {
                slot.rev.get();
            }
            None => {
                self.i().revision.get();
            }
        }
    }

    /// The selection. Tracked.
    pub fn selection(&self) -> Selection {
        self.i().selection.get()
    }

    pub fn can_undo(&self) -> bool {
        self.i().history.get().0
    }

    pub fn can_redo(&self) -> bool {
        self.i().history.get().1
    }

    /// The pan and zoom. Tracked.
    pub fn viewport(&self) -> Viewport {
        self.i().viewport.get()
    }

    /// The wire being drawn, if any. Tracked.
    pub fn pending_wire(&self) -> Option<PendingWire> {
        self.i().wire.get()
    }

    /// A port's role in the wire being drawn. Tracked; changes only when a
    /// drag starts or ends or the target port changes.
    pub fn port_hint(&self, port: PortId) -> PortHint {
        let Some(wire) = self.i().wire.with(|w| w.as_ref().map(|w| w.from)) else {
            return PortHint::Idle;
        };
        if wire == port {
            return PortHint::Source;
        }
        if self.i().wire_target.get() == Some(port) {
            return PortHint::Target;
        }
        let candidate = self
            .i()
            .wire_candidates
            .with(|c| c.as_ref().is_some_and(|c| c.contains(&port)));
        if candidate {
            PortHint::Candidate
        } else {
            PortHint::Idle
        }
    }

    pub fn config(&self) -> Config {
        self.i().config_sig.get();
        self.i().config.borrow().clone()
    }

    pub fn configure(&self, f: impl FnOnce(&mut Config)) {
        f(&mut self.i().config.borrow_mut());
        self.i().config_sig.update(|v| *v += 1);
    }

    // ---- editing -------------------------------------------------------

    /// Make an undoable change (see [`GraphState::edit`]) and update the
    /// canvas.
    pub fn edit<R>(
        &self,
        f: impl FnOnce(&mut Tx<'_, N, P, E>) -> Result<R, GraphError>,
    ) -> Result<R, GraphError> {
        let r = self.i().state.borrow_mut().edit(f);
        self.sync();
        r
    }

    /// Connect two ports (in either order) under the view's rules.
    pub fn connect(&self, a: PortId, b: PortId) -> Result<EdgeId, GraphError> {
        let data = {
            let inner = self.i();
            let state = inner.state.borrow();
            let plan = check_connect(state.graph(), &*self.i().rules, a, b)?;
            (self.i().new_edge)(state.graph(), plan.from, plan.to)
        };
        let inner = self.i();
        self.edit(move |tx| tx.connect(&*inner.rules, a, b, data))
    }

    /// Whether `a` and `b` may be connected, and how. Untracked.
    pub fn check_connect(&self, a: PortId, b: PortId) -> Result<ConnectPlan, GraphError> {
        check_connect(self.i().state.borrow().graph(), &*self.i().rules, a, b)
    }

    pub fn undo(&self) -> bool {
        let done = self.i().state.borrow_mut().undo();
        self.sync();
        done
    }

    pub fn redo(&self) -> bool {
        let done = self.i().state.borrow_mut().redo();
        self.sync();
        done
    }

    pub fn set_selection(&self, selection: Selection) {
        self.i().state.borrow_mut().set_selection(selection);
        self.sync();
    }

    pub fn select_all(&self) {
        let all = {
            let inner = self.i();
            let state = inner.state.borrow();
            Selection {
                nodes: state.graph().node_ids().collect(),
                edges: state.graph().edge_ids().collect(),
            }
        };
        self.set_selection(all);
    }

    /// Remove the selected nodes and edges, as one undo step.
    pub fn delete_selected(&self) {
        let _ = self.edit(|tx| tx.remove_selected());
    }

    /// Replace the whole state (a loaded file) and redraw.
    pub fn replace_state(&self, state: GraphState<N, P, E>) {
        *self.i().port_owner.borrow_mut() = state.graph().ports().map(|p| (p.id, p.node)).collect();
        *self.i().state.borrow_mut() = state;
        let (nodes, edges, sel, hist, positions) = {
            let inner = self.i();
            let s = inner.state.borrow();
            let g = s.graph();
            let positions: Vec<(NodeId, Point)> = self
                .i()
                .nodes
                .borrow()
                .keys()
                .filter_map(|n| Some((*n, g.node(*n)?.pos)))
                .collect();
            (
                g.node_ids().collect::<Vec<_>>(),
                g.edge_ids().collect::<Vec<_>>(),
                s.selection().clone(),
                (s.can_undo(), s.can_redo()),
                positions,
            )
        };
        batch(|| {
            // Nodes that stay mounted (same id) take the new position and data.
            for (n, pos) in positions {
                if let Some(slot) = self.node_slot(n) {
                    slot.pos.set_if_changed(pos);
                    slot.rev.update(|r| *r += 1);
                }
            }
            let ports: Vec<PortSlot> = self.i().ports.borrow().values().copied().collect();
            for slot in ports {
                slot.rev.update(|r| *r += 1);
            }
            self.i().node_ids.set_if_changed(nodes);
            self.i().edge_ids.set_if_changed(edges);
            self.apply_selection(sel);
            self.i().history.set_if_changed(hist);
            self.i().revision.update(|r| *r += 1);
        });
    }

    // ---- viewport ------------------------------------------------------

    pub fn set_viewport(&self, viewport: Viewport) {
        // A view someone set is theirs: the mount's fit is over.
        self.i().fit_open.borrow().set(false);
        self.i().viewport.set_if_changed(viewport);
    }

    /// Multiply the zoom by `factor` around the canvas centre.
    pub fn zoom_by(&self, factor: f32) {
        let size = untracked(|| self.i().canvas_size.get());
        let center = Point::new(size.width / 2.0, size.height / 2.0);
        self.zoom_around(factor, center);
    }

    /// Multiply the zoom by `factor`, keeping the graph point under `anchor`
    /// (canvas pixels) in place.
    pub fn zoom_around(&self, factor: f32, anchor: Point) {
        let cfg = self.i().config.borrow().clone();
        let v = untracked(|| self.i().viewport.get());
        self.set_viewport(v.zoomed_around(v.zoom * factor, anchor, cfg.min_zoom, cfg.max_zoom));
    }

    /// Pan and zoom so every node is in view.
    pub fn fit_view(&self) {
        if let Some(viewport) = untracked(|| self.fitted_viewport()) {
            self.set_viewport(viewport);
        }
    }

    /// The canvas's `fit_on_mount`: [`Self::fit_view`] that leaves the fit
    /// open and tracks the nodes it read.
    pub(crate) fn fit_while_open(&self) {
        if let Some(viewport) = self.fitted_viewport() {
            self.i().viewport.set_if_changed(viewport);
        }
    }

    /// The viewport [`Self::fit_view`] sets (tracked in the nodes); `None`
    /// while the canvas has no size.
    fn fitted_viewport(&self) -> Option<Viewport> {
        let Some(bounds) = self.content_bounds() else {
            return Some(Viewport::default());
        };
        let cfg = self.i().config.borrow().clone();
        let size = untracked(|| self.i().canvas_size.get());
        if size.width <= 0.0 || size.height <= 0.0 {
            return None;
        }
        Some(Viewport::fitting(
            bounds,
            size,
            40.0,
            cfg.min_zoom,
            cfg.max_zoom.min(1.0),
        ))
    }

    /// The rectangle holding every node, in graph space (tracked per node).
    pub fn content_bounds(&self) -> Option<Rect> {
        let ids = self.i().node_ids.get();
        ids.iter()
            .filter_map(|id| self.node_rect(*id))
            .reduce(|a, b| a.union(&b))
    }

    /// A node's rectangle in graph space. Tracked.
    pub fn node_rect(&self, node: NodeId) -> Option<Rect> {
        let slot = self.i().nodes.borrow().get(&node).copied();
        match slot {
            Some(s) => Some(Rect::from_origin_size(s.pos.try_get()?, s.size.try_get()?)),
            None => {
                self.i().revision.get();
                self.i().mounts.get();
                let pos = self.i().state.borrow().graph().node(node)?.pos;
                Some(Rect::from_origin_size(pos, Size::default()))
            }
        }
    }
}

mod canvas_geometry;
mod mount;
