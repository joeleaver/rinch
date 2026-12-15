//! Shared fixtures: the row-and-panel page and a painted frame.

use crate::app::*;
use rinch_dom::perf::FrameStats;

pub(super) const SIZE: (u32, u32) = (800, 600);

pub(super) const CSS: &str = "
    .row { height: 20px; }
    .row:hover { background-color: rgb(200, 0, 0); }
    .panel { position: relative; width: 400px; height: 300px; }
    .float { position: absolute; left: 10px; top: 10px; width: 50px; height: 50px;
             background: rgb(0, 0, 200); }
";

/// Ten rows with a `:hover` rule, and a positioned panel holding an absolute
/// box. Returns the app and the absolute box's id.
pub(super) fn mount() -> (RinchApp, NodeHandle) {
    let float: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let float_out = float.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let style = scope.create_element("style");
        let css = scope.create_text(CSS);
        style.append_child(&css);
        root.append_child(&style);
        for i in 0..10 {
            let row = scope.create_element("div");
            row.set_attribute("class", "row");
            let t = scope.create_text(&format!("row {i}"));
            row.append_child(&t);
            root.append_child(&row);
        }
        let panel = scope.create_element("div");
        panel.set_attribute("class", "panel");
        let f = scope.create_element("div");
        f.set_attribute("class", "float");
        panel.append_child(&f);
        root.append_child(&panel);
        *float_out.borrow_mut() = Some(f);
        root
    });
    app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
    let f = float.borrow().clone().expect("mounted");
    (app, f)
}

/// One redraw, as `RinchRuntime::paint` performs it.
pub(super) fn frame(app: &mut RinchApp) -> FrameStats {
    app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
    let _ = app.build_pixels(1.0, SIZE, false);
    app.end_perf_frame().expect("a mounted app has a document")
}

pub(super) fn frame_at(app: &mut RinchApp, size: (u32, u32)) -> FrameStats {
    app.resize_layout(size.0, size.1);
    let _ = app.build_pixels(1.0, size, false);
    app.end_perf_frame().expect("a mounted app has a document")
}
