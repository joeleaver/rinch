//! The zoom buttons in the canvas's corner.

use std::rc::Rc;

use rinch_core::dom::{NodeHandle, RenderScope};

use crate::view::GraphView;

pub(super) fn build_controls<N: Clone, P: Clone, E: Clone>(
    scope: &mut RenderScope,
    view: &GraphView<N, P, E>,
) -> NodeHandle {
    let bar = scope.create_element("div");
    bar.set_attribute("class", "rinch-graph-controls");
    type Action<N, P, E> = Rc<dyn Fn(&GraphView<N, P, E>)>;
    let buttons: [(&str, &str, Action<N, P, E>); 3] = [
        ("+", "Zoom in", Rc::new(|v| v.zoom_by(1.2))),
        ("\u{2212}", "Zoom out", Rc::new(|v| v.zoom_by(1.0 / 1.2))),
        ("Fit", "Fit to view", Rc::new(|v| v.fit_view())),
    ];
    for (label, title, action) in buttons {
        let b = scope.create_element("button");
        b.set_attribute("class", "rinch-graph-control");
        b.set_attribute("title", title);
        b.append_child(&scope.create_text(label));
        let v = *view;
        let handler = scope.register_handler(move || action(&v));
        b.set_attribute("data-rid", &handler.0.to_string());
        bar.append_child(&b);
    }
    bar
}
