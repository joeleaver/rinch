//! Nodes: each node's frame, and dragging nodes (and the selection).

use std::cell::Cell;
use std::rc::Rc;

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::{Drag, batch, get_click_context, untracked};

use rinch_graph_core::{NodeId, Point, Selection, Size};

use crate::view::GraphView;

pub(super) fn build_node<N: Clone, P: Clone, E: Clone>(
    scope: &mut RenderScope,
    view: &GraphView<N, P, E>,
    id: NodeId,
    render: &dyn Fn(&mut RenderScope, NodeId) -> NodeHandle,
) -> NodeHandle {
    let frame = scope.create_element("div");
    frame.set_attribute("class", "rinch-graph-node");
    frame.set_attribute("data-node", &id.0.to_string());
    let frame_bounds = frame.bounds_signal();
    let Some(slot) = view.mount_node(id, frame_bounds) else {
        return frame;
    };

    {
        let f = frame.clone();
        scope.create_effect(move || {
            let Some(p) = slot.pos.try_get() else { return };
            f.set_styles(&[
                ("left", &format!("{}px", p.x)),
                ("top", &format!("{}px", p.y)),
            ]);
        });
    }
    {
        let f = frame.clone();
        scope.create_effect(move || {
            if slot.selected.try_get().unwrap_or(false) {
                f.add_class("selected");
            } else {
                f.remove_class("selected");
            }
        });
    }
    {
        // The frame's size in graph units, for fitting, marquee and wires.
        let v = *view;
        let f = frame.clone();
        scope.create_effect(move || {
            let b = frame_bounds.get();
            if b.width <= 0.0 && b.height <= 0.0 {
                return;
            }
            let z = untracked(|| v.viewport().zoom);
            let painted = Size::new(b.width / z, b.height / z);
            if untracked(|| slot.size.try_get()) != Some(Size::default()) {
                slot.size.set_if_changed(painted);
                return;
            }
            // The canvas may have fitted since this box was laid out, so `z`
            // need not be the zoom it was painted at: ask for the size without
            // the zoom. The next measurement is at the new zoom.
            let laid_out = f.layout_size().map(|(w, h)| Size::new(w, h));
            slot.size.set_if_changed(laid_out.unwrap_or(painted));
            v.node_measured(id);
        });
    }

    // Press: select, then drag the selection.
    {
        let v = *view;
        let handler = scope.register_handler(move || node_press(&v, id));
        frame.set_attribute("data-rid", &handler.0.to_string());
    }

    let body = render(scope, id);
    frame.append_child(&body);
    frame
}

pub(super) fn node_press<N: Clone, P: Clone, E: Clone>(view: &GraphView<N, P, E>, id: NodeId) {
    let ctx = get_click_context();
    let additive = ctx.modifiers.shift || ctx.modifiers.ctrl || ctx.modifiers.meta;
    let mut sel = untracked(|| view.selection());
    if additive {
        if !sel.nodes.remove(&id) {
            sel.nodes.insert(id);
        }
        view.set_selection(sel);
        return;
    }
    let was_selected = sel.nodes.contains(&id);
    if !was_selected {
        sel = Selection::nodes([id]);
        view.set_selection(sel.clone());
    }
    let nodes: Vec<NodeId> = sel.nodes.iter().copied().collect();
    let starts: Vec<(NodeId, Point)> = nodes
        .iter()
        .filter_map(|n| Some((*n, untracked(|| view.node_slot(*n)?.pos.try_get())?)))
        .collect();
    let (sx, sy) = (ctx.mouse_x, ctx.mouse_y);
    let moved = Rc::new(Cell::new(false));
    let (moved_end, v, v_end, v_cancel) = (moved.clone(), *view, *view, *view);
    let (nodes_end, nodes_cancel) = (nodes.clone(), nodes);
    view.i().dragging.set(true);
    Drag::absolute()
        .on_move(move |x, y| {
            if !moved.get() && (x - sx).abs() + (y - sy).abs() < 3.0 {
                return;
            }
            moved.set(true);
            v.graph_touched();
            let zoom = untracked(|| v.viewport().zoom);
            let snap = v.i().config.borrow().snap;
            let (dx, dy) = ((x - sx) / zoom, (y - sy) / zoom);
            batch(|| {
                for (n, start) in &starts {
                    if let Some(slot) = v.node_slot(*n) {
                        slot.pos.set_if_changed(start.offset(dx, dy).snapped(snap));
                    }
                }
            });
        })
        .on_end(move |_, _| {
            if moved_end.get() {
                v_end.commit_drag(&nodes_end);
            } else {
                v_end.i().dragging.set(false);
                if was_selected {
                    // A click on one of several selected nodes picks it alone.
                    v_end.set_selection(Selection::nodes([id]));
                }
            }
        })
        .on_cancel(move |_, _| v_cancel.revert_drag(&nodes_cancel))
        .start();
}
