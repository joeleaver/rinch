//! Ports: the dot a node body places, and drawing and re-routing wires from it.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::{Drag, batch, get_click_context, untracked};

use rinch_graph_core::{EdgeId, Point, PortDir, PortId};

use super::canvas_point;
use crate::view::{GraphView, PendingWire, PortHint};

impl<N: Clone + 'static, P: Clone + 'static, E: Clone + 'static> GraphView<N, P, E> {
    /// The dot for `port`, to place inside a node body. Pressing it draws a
    /// wire; its position is measured, and wires attach to its centre. Style
    /// it through the `rinch-graph-port` class (plus `in`/`out`, and
    /// `source`/`candidate`/`target` while a wire is drawn).
    pub fn port_dot(&self, scope: &mut RenderScope, port: PortId) -> NodeHandle {
        let dot = scope.create_element("span");
        let dir = untracked(|| {
            self.i()
                .state
                .borrow()
                .graph()
                .port(port)
                .map(|p| (p.dir, p.node))
        });
        let Some((dir, node)) = dir else {
            return dot;
        };
        let side = if dir == PortDir::In { "in" } else { "out" };
        dot.set_attribute("data-port", &port.0.to_string());
        let slot = self.mount_port(port);

        {
            let v = *self;
            let d = dot.clone();
            scope.create_effect(rinch_core::leftovers::runs_again(move || {
                let hint = match v.port_hint(port) {
                    PortHint::Idle => "",
                    PortHint::Source => " source",
                    PortHint::Candidate => " candidate",
                    PortHint::Target => " target",
                };
                d.set_attribute("class", &format!("rinch-graph-port {side}{hint}"));
            }));
        }
        {
            // Measure the dot's centre relative to its node's frame. The
            // frame is created before its ports, so its bounds are already
            // current when the dot's change arrives; it is read untracked.
            let v = *self;
            let dot_bounds = dot.bounds_signal();
            scope.create_effect(rinch_core::leftovers::runs_again(move || {
                let b = dot_bounds.get();
                if b.width <= 0.0 && b.height <= 0.0 {
                    return;
                }
                let frame = untracked(|| {
                    v.i()
                        .frames
                        .borrow()
                        .get(&node)
                        .copied()
                        .and_then(|f| f.try_get())
                });
                let Some(f) = frame else { return };
                let z = untracked(|| v.viewport().zoom);
                let off = Point::new(
                    (b.x + b.width / 2.0 - f.x) / z,
                    (b.y + b.height / 2.0 - f.y) / z,
                );
                slot.offset.set_if_changed(Some(off));
            }));
        }
        {
            let v = *self;
            let handler = scope.register_handler(move || port_press(&v, port));
            dot.set_attribute("data-rid", &handler.0.to_string());
        }
        dot
    }
}

pub(super) fn port_press<N: Clone + 'static, P: Clone + 'static, E: Clone + 'static>(
    view: &GraphView<N, P, E>,
    port: PortId,
) {
    let ctx = get_click_context();
    // Pressing an input that already has a wire picks that wire up: it can be
    // moved to another input, or dropped on empty canvas to delete it.
    let picked = untracked(|| {
        let inner = view.i();
        let state = inner.state.borrow();
        let g = state.graph();
        let p = g.port(port)?;
        if p.dir != PortDir::In {
            return None;
        }
        let e = *g.port_edges(port).last()?;
        Some((e, g.edge(e)?.from))
    });
    let (from, lifted) = match picked {
        Some((edge, from)) => (from, Some(edge)),
        None => (port, None),
    };

    let mut candidates = view.candidates_for(from);
    if let Some(edge) = lifted {
        // With the lifted wire gone, its old input is a candidate too.
        candidates.extend(candidates_without(view, edge, from));
    }
    let candidates = Rc::new(candidates);
    let start = untracked(|| view.port_point(from)).unwrap_or_default();
    batch(|| {
        view.i().wire_candidates.set(Some(candidates.clone()));
        view.i().wire_target.set(None);
        view.i().wire.set(Some(PendingWire {
            from,
            cursor: start,
        }));
    });

    let (sx, sy) = (ctx.mouse_x, ctx.mouse_y);
    let moved = Rc::new(Cell::new(false));
    let (moved_end, v, v_end, v_cancel) = (moved.clone(), *view, *view, *view);
    Drag::absolute()
        .on_move(move |x, y| {
            if !moved.get() && (x - sx).abs() + (y - sy).abs() < 3.0 {
                return;
            }
            moved.set(true);
            let vp = untracked(|| v.viewport());
            let g = vp.to_graph(canvas_point(&v, x, y));
            let radius = v.i().config.borrow().port_snap_radius / vp.zoom;
            let target = v.port_near(g, radius, &candidates);
            batch(|| {
                v.i().wire.set(Some(PendingWire { from, cursor: g }));
                v.i().wire_target.set_if_changed(target);
            });
        })
        .on_end(move |x, y| {
            let target = untracked(|| v_end.i().wire_target.get());
            let vp = untracked(|| v_end.viewport());
            let drop = vp.to_graph(canvas_point(&v_end, x, y));
            clear_wire(&v_end);
            if !moved_end.get() {
                return;
            }
            match (target, lifted) {
                (Some(t), Some(edge)) => {
                    let data = untracked(|| {
                        v_end
                            .i()
                            .state
                            .borrow()
                            .graph()
                            .edge(edge)
                            .map(|e| e.data.clone())
                    });
                    let inner = v_end.i();
                    let _ = v_end.edit(move |tx| {
                        tx.disconnect(edge)?;
                        match data {
                            Some(d) => tx.connect(&*inner.rules, from, t, d).map(|_| ()),
                            None => Ok(()),
                        }
                    });
                }
                (Some(t), None) => {
                    let _ = v_end.connect(from, t);
                }
                (None, Some(edge)) => {
                    let _ = v_end.edit(|tx| tx.disconnect(edge));
                }
                (None, None) => {
                    let cb = v_end.i().connect_to_empty.borrow().clone();
                    if let Some(cb) = cb {
                        cb(from, drop);
                    }
                }
            }
        })
        .on_cancel(move |_, _| clear_wire(&v_cancel))
        .start();
}

/// The ports `from` could connect to if `edge` were gone.
pub(super) fn candidates_without<N: Clone, P: Clone, E: Clone>(
    view: &GraphView<N, P, E>,
    edge: EdgeId,
    from: PortId,
) -> HashSet<PortId> {
    let graph = view.i().state.borrow().graph().clone();
    let mut probe = rinch_graph_core::GraphState::from_graph(graph);
    if probe.edit(|tx| tx.disconnect(edge)).is_err() {
        return HashSet::new();
    }
    let g = probe.graph();
    g.ports()
        .filter(|p| rinch_graph_core::check_connect(g, &*view.i().rules, from, p.id).is_ok())
        .map(|p| p.id)
        .collect()
}

pub(super) fn clear_wire<N, P, E>(view: &GraphView<N, P, E>) {
    batch(|| {
        view.i().wire.set(None);
        view.i().wire_target.set(None);
        view.i().wire_candidates.set(None);
    });
}
