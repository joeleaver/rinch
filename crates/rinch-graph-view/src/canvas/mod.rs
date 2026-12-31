//! The canvas: [`graph_canvas`] builds the DOM for a [`GraphView`] and wires
//! up every pointer and key interaction.
//!
//! ```text
//! div.rinch-graph            (focusable; pan, marquee, edge picking, keys, wheel)
//! ├── style
//! ├── div.rinch-graph-world  (one transform: the viewport)
//! │   ├── svg.rinch-graph-edges   (pointer-events: none)
//! │   │   ├── path × edges
//! │   │   └── path (the wire being drawn)
//! │   └── div.rinch-graph-node × nodes  (app body inside)
//! ├── div.rinch-graph-marquee
//! └── div.rinch-graph-controls
//! ```

mod controls;
mod edges;
mod keys;
mod nodes;
mod ports;
mod wheel;

use controls::build_controls;
use edges::build_edge_layer;
use keys::canvas_key;
use nodes::build_node;
use wheel::{WheelGesture, wheel_now};

#[doc(hidden)]
pub use wheel::__set_wheel_clock;
pub use wheel::NO_WHEEL_ATTR;

use std::cell::Cell;
use std::rc::Rc;

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::{
    Drag, KeyEventData, WheelEvent, for_each_dom_typed, get_click_context, untracked,
};

use rinch_graph_core::{NodeId, Point, PortId, Rect, Selection, Size};

use crate::geometry::Viewport;
use crate::style::CANVAS_CSS;
use crate::view::GraphView;

/// Called when a wire is dropped on empty canvas: the port it came from and
/// the drop point in graph space. The usual answer is a menu of nodes to add
/// there, connected.
pub type ConnectToEmpty = Rc<dyn Fn(PortId, Point)>;

/// Options for [`graph_canvas`].
#[derive(Clone, Default)]
pub struct CanvasOptions {
    /// Extra inline style for the canvas element; give it a size here
    /// (it fills its container by default).
    pub style: String,
    /// Show the zoom buttons in the corner.
    pub controls: bool,
    /// Draw a dot grid behind the graph.
    pub grid: bool,
    pub on_connect_to_empty: Option<ConnectToEmpty>,
    /// Fit the view to the graph once the canvas has a size. On desktop the
    /// fit stays open until a frame has shown it, so a window given another
    /// size than it was mounted at is fitted to the one it gets, and measured
    /// nodes are fitted whole. A pan, a zoom or a
    /// [`set_viewport`](GraphView::set_viewport) ends it at once; a resize
    /// after it does not fit again.
    pub fit_on_mount: bool,
}

/// Build the canvas for `view`. `render_node` draws the inside of a node; it
/// runs once per node, when the node appears, inside the node's own scope.
/// Place each port's dot with [`GraphView::port_dot`] where the body wants it;
/// a port without a dot attaches its wires to the middle of the node's side.
pub fn graph_canvas<N, P, E>(
    scope: &mut RenderScope,
    view: &GraphView<N, P, E>,
    render_node: impl Fn(&mut RenderScope, NodeId) -> NodeHandle + 'static,
    options: CanvasOptions,
) -> NodeHandle
where
    N: Clone + 'static,
    P: Clone + 'static,
    E: Clone + 'static,
{
    let render_node = Rc::new(render_node);
    let root = scope.create_element("div");
    root.set_attribute("class", "rinch-graph");
    root.set_attribute("tabindex", "0");
    if !options.style.is_empty() {
        root.set_attribute("style", &options.style);
    }

    let css = scope.create_element("style");
    css.append_child(&scope.create_text(CANVAS_CSS));
    root.append_child(&css);

    // The canvas's own size and origin.
    let root_bounds = root.bounds_signal();
    {
        let v = *view;
        let open = Rc::new(Cell::new(options.fit_on_mount));
        *v.i().fit_open.borrow_mut() = open.clone();
        let asked = Rc::new(Cell::new(false));
        let doc = root.doc_key();
        scope.create_effect(move || {
            let b = root_bounds.get();
            v.i()
                .canvas_size
                .set_if_changed(Size::new(b.width, b.height));
            if !open.get() || b.width <= 0.0 || b.height <= 0.0 {
                return;
            }
            // Tracks the nodes while open: they are measured after the canvas.
            v.fit_while_open();
            if !asked.replace(true) {
                let (open_at_frame, asked) = (open.clone(), asked.clone());
                let waits = rinch_core::frame_notify::on_next_frame(doc, move || {
                    open_at_frame.set(false);
                    asked.set(false);
                });
                if !waits {
                    open.set(false);
                }
            }
        });
    }

    // Grid: a dot pattern that follows the pan and zoom.
    if options.grid {
        let v = *view;
        let el = root.clone();
        scope.create_effect(move || {
            let vp = v.viewport();
            let step = 20.0 * vp.zoom;
            el.set_styles(&[
                (
                    "background-image",
                    "radial-gradient(circle, var(--rinch-graph-grid, #cdd2d9) 1px, transparent 1.5px)",
                ),
                ("background-size", &format!("{step}px {step}px")),
                (
                    "background-position",
                    &format!("{}px {}px", vp.x.rem_euclid(step), vp.y.rem_euclid(step)),
                ),
            ]);
        });
    }

    // ---- the world layer ------------------------------------------------
    let world = scope.create_element("div");
    world.set_attribute("class", "rinch-graph-world");
    {
        let v = *view;
        let world = world.clone();
        scope.create_effect(move || {
            let vp = v.viewport();
            world.set_style(
                "transform",
                &format!("translate({}px, {}px) scale({})", vp.x, vp.y, vp.zoom),
            );
        });
    }
    root.append_child(&world);

    build_edge_layer(scope, view, &world);

    let nodes_parent = world.clone();
    {
        let v = *view;
        let render = render_node.clone();
        let ids = v.i().node_ids;
        for_each_dom_typed(
            scope,
            &nodes_parent,
            move || ids.get(),
            |id: &NodeId| id.0.to_string(),
            move |id, item| build_node(item, &v, id, &*render),
        );
    }

    // ---- overlays -------------------------------------------------------
    let marquee = scope.create_element("div");
    marquee.set_attribute("class", "rinch-graph-marquee");
    {
        let v = *view;
        let m = marquee.clone();
        scope.create_effect(move || match v.i().marquee.get() {
            Some(r) => {
                let vp = v.viewport();
                let a = vp.to_canvas(Point::new(r.x, r.y));
                m.set_styles(&[
                    ("display", "block"),
                    ("left", &format!("{}px", a.x)),
                    ("top", &format!("{}px", a.y)),
                    ("width", &format!("{}px", r.width * vp.zoom)),
                    ("height", &format!("{}px", r.height * vp.zoom)),
                ]);
            }
            None => m.set_style("display", "none"),
        });
    }
    root.append_child(&marquee);

    if options.controls {
        root.append_child(&build_controls(scope, view));
    }

    // ---- canvas pointer: edge pick, marquee, pan --------------------------
    {
        let v = *view;
        let handler = scope.register_handler(move || canvas_press(&v));
        root.set_attribute("data-rid", &handler.0.to_string());
    }

    // ---- keys -------------------------------------------------------------
    {
        let v = *view;
        let handler = scope.register_key_handler(move |k: &KeyEventData| canvas_key(&v, k));
        root.set_attribute("data-onkeydown", &handler.0.to_string());
    }

    // ---- wheel: zoom on ctrl/cmd+wheel and pinch, pan otherwise ----------
    {
        let v = *view;
        let gesture = WheelGesture::new(Some(root.clone()));
        let handler =
            scope.register_wheel_handler(move |w: &WheelEvent| gesture.wheel(&v, w, wheel_now()));
        root.set_attribute("data-onwheel", &handler.0.to_string());
    }

    // Port dots look up the drop callback through the view.
    *view.i().connect_to_empty.borrow_mut() = options.on_connect_to_empty.clone();
    *view.i().canvas_origin.borrow_mut() = Some(root_bounds);

    root
}

/// The pointer position in canvas pixels.
pub(super) fn canvas_point(
    view: &GraphView<impl Sized, impl Sized, impl Sized>,
    x: f32,
    y: f32,
) -> Point {
    let origin = view
        .i()
        .canvas_origin
        .borrow()
        .map(|b| untracked(|| b.get()))
        .map_or((0.0, 0.0), |b| (b.x, b.y));
    Point::new(x - origin.0, y - origin.1)
}

fn canvas_press<N: Clone, P: Clone, E: Clone>(view: &GraphView<N, P, E>) {
    let ctx = get_click_context();
    let additive = ctx.modifiers.shift || ctx.modifiers.ctrl || ctx.modifiers.meta;
    let vp = untracked(|| view.viewport());
    let start = canvas_point(view, ctx.mouse_x, ctx.mouse_y);
    let g = vp.to_graph(start);

    // An edge under the pointer.
    if let Some(e) = view.edge_at(g, 8.0 / vp.zoom) {
        let mut sel = untracked(|| view.selection());
        if additive {
            if !sel.edges.remove(&e) {
                sel.edges.insert(e);
            }
        } else {
            sel = Selection::edges([e]);
        }
        view.set_selection(sel);
        return;
    }

    if additive {
        // Marquee: add the nodes it touches to the selection.
        let v = *view;
        let v_end = *view;
        let v_cancel = *view;
        let base = untracked(|| view.selection());
        Drag::absolute()
            .on_move(move |x, y| {
                let p = vp.to_graph(canvas_point(&v, x, y));
                v.i().marquee.set(Some(Rect::from_corners(g, p)));
            })
            .on_end(move |_, _| {
                if let Some(r) = untracked(|| v_end.i().marquee.get()) {
                    let mut sel = base.clone();
                    sel.nodes.extend(v_end.nodes_in(r));
                    v_end.i().marquee.set(None);
                    v_end.set_selection(sel);
                }
            })
            .on_cancel(move |_, _| v_cancel.i().marquee.set(None))
            .start();
        return;
    }

    // Pan; a press that does not move clears the selection.
    let v = *view;
    let v_end = *view;
    let moved = Rc::new(Cell::new(false));
    let moved_end = moved.clone();
    let (sx, sy) = (ctx.mouse_x, ctx.mouse_y);
    Drag::absolute()
        .on_move(move |x, y| {
            if !moved.get() && (x - sx).abs() + (y - sy).abs() < 3.0 {
                return;
            }
            moved.set(true);
            v.set_viewport(Viewport {
                x: vp.x + (x - sx),
                y: vp.y + (y - sy),
                zoom: vp.zoom,
            });
        })
        .on_end(move |_, _| {
            if !moved_end.get() {
                v_end.set_selection(Selection::default());
            }
        })
        .start();
}
