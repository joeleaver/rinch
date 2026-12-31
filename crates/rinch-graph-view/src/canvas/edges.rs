//! Edges: the SVG layer of wires, and picking one.

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::{for_each_dom_typed, untracked};

use rinch_graph_core::{EdgeId, PortDir, Rect};

use crate::geometry::edge_path;
use crate::view::GraphView;

pub(super) fn build_edge_layer<N: Clone, P: Clone, E: Clone>(
    scope: &mut RenderScope,
    view: &GraphView<N, P, E>,
    world: &NodeHandle,
) {
    let svg = scope.create_element("svg");
    svg.set_attribute("class", "rinch-graph-edges");
    svg.set_attribute("preserveAspectRatio", "none");
    svg.set_attribute("fill", "none");
    {
        // Size the SVG to hold every node with room to spare, so the shapes
        // stay inside its box (damage and culling go by the box).
        let v = *view;
        let s = svg.clone();
        scope.create_effect(rinch_core::leftovers::runs_again(move || {
            let mut r = v.content_bounds().unwrap_or(Rect::new(0.0, 0.0, 1.0, 1.0));
            if let Some(w) = v.i().wire.get() {
                r = r.union(&Rect::new(w.cursor.x, w.cursor.y, 0.0, 0.0));
            }
            let m = 400.0;
            let (x, y, w, h) = (
                (r.x - m).floor(),
                (r.y - m).floor(),
                (r.width + 2.0 * m).ceil(),
                (r.height + 2.0 * m).ceil(),
            );
            s.set_attribute("viewBox", &format!("{x} {y} {w} {h}"));
            s.set_styles(&[
                ("left", &format!("{x}px")),
                ("top", &format!("{y}px")),
                ("width", &format!("{w}px")),
                ("height", &format!("{h}px")),
            ]);
        }));
    }
    world.append_child(&svg);

    {
        let v = *view;
        let ids = v.i().edge_ids;
        for_each_dom_typed(
            scope,
            &svg,
            move || ids.get(),
            |id: &EdgeId| id.0.to_string(),
            move |id, item| build_edge(item, &v, id),
        );
    }

    // The wire being drawn.
    let wire = scope.create_element("path");
    wire.set_attribute("class", "rinch-graph-wire");
    {
        let v = *view;
        let w = wire.clone();
        scope.create_effect(rinch_core::leftovers::runs_again(move || {
            let Some(pending) = v.i().wire.get() else {
                w.set_attribute("d", "");
                return;
            };
            let cfg = v.config();
            let target = v.i().wire_target.get();
            let Some(from_pt) = v.port_point(pending.from) else {
                return;
            };
            let end = target
                .and_then(|t| v.port_point(t))
                .unwrap_or(pending.cursor);
            let from_is_out = untracked(|| {
                v.i()
                    .state
                    .borrow()
                    .graph()
                    .port(pending.from)
                    .is_some_and(|p| p.dir == PortDir::Out)
            });
            let (a, b) = if from_is_out {
                (from_pt, end)
            } else {
                (end, from_pt)
            };
            w.set_attribute("d", &edge_path(a, b, cfg.edge_shape, cfg.flow));
            w.set_attribute(
                "stroke",
                if target.is_some() {
                    "#40c057"
                } else {
                    "#868e96"
                },
            );
        }));
    }
    wire.set_attribute("stroke-width", "2");
    wire.set_attribute("stroke-dasharray", "6 4");
    svg.append_child(&wire);
}

pub(super) fn build_edge<N: Clone, P: Clone, E: Clone>(
    scope: &mut RenderScope,
    view: &GraphView<N, P, E>,
    id: EdgeId,
) -> NodeHandle {
    let path = scope.create_element("path");
    path.set_attribute("class", "rinch-graph-edge");
    path.set_attribute("data-edge", &id.0.to_string());
    path.set_attribute("stroke-linecap", "round");
    let slot = view.mount_edge(id);
    let v = *view;
    let p = path.clone();
    scope.create_effect(rinch_core::leftovers::runs_again(move || {
        let cfg = v.config();
        match v.edge_points(id) {
            Some((a, b)) => p.set_attribute("d", &edge_path(a, b, cfg.edge_shape, cfg.flow)),
            None => p.set_attribute("d", ""),
        }
    }));
    let p = path.clone();
    scope.create_effect(rinch_core::leftovers::runs_again(move || {
        let selected = slot.selected.try_get().unwrap_or(false);
        p.set_attribute("stroke", if selected { "#228be6" } else { "#9aa3ad" });
        p.set_attribute("stroke-width", if selected { "3" } else { "2" });
    }));
    path
}
