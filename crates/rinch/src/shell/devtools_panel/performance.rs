//! The Performance panel.

use rinch_core::dom::{NodeHandle, RenderScope};

use super::tree::count_nodes_in_doc;
use crate::shell::devtools_store::{DevToolsStore, MainDocRef};

pub(super) fn render_performance_panel(
    scope: &mut RenderScope,
    store: DevToolsStore,
) -> NodeHandle {
    let fps_signal = store.fps;
    let frame_time_signal = store.frame_time_ms;
    let doc_version = store.doc_version;
    let main_doc = rinch_core::use_context::<MainDocRef>();

    let container = scope.create_element("div");

    // FPS
    let fps_div = scope.create_element("div");
    fps_div.set_attribute("class", "perf-fps");
    scope.create_effect({
        let fps_div = fps_div.clone();
        move || {
            fps_div.set_text(&format!("{:.0}", fps_signal.get()));
        }
    });
    container.append_child(&fps_div);

    let fps_label = scope.create_element("div");
    fps_label.set_attribute(
        "style",
        "text-align: center; color: #808080; margin-bottom: 16px;",
    );
    let fps_text = scope.create_text("FPS");
    fps_label.append_child(&fps_text);
    container.append_child(&fps_label);

    // Stats
    let stats = scope.create_element("div");
    stats.set_attribute("style", "padding: 0 8px;");

    // Frame time
    let ft_row = scope.create_element("div");
    ft_row.set_attribute("class", "perf-stat");
    let ft_label = scope.create_element("span");
    ft_label.set_attribute("class", "perf-stat-label");
    let t = scope.create_text("Frame time");
    ft_label.append_child(&t);
    ft_row.append_child(&ft_label);
    let ft_value = scope.create_element("span");
    ft_value.set_attribute("class", "perf-stat-value");
    scope.create_effect({
        let ft_value = ft_value.clone();
        move || {
            ft_value.set_text(&format!("{:.2} ms", frame_time_signal.get()));
        }
    });
    ft_row.append_child(&ft_value);
    stats.append_child(&ft_row);

    // Node count — reads directly from main document
    let nc_row = scope.create_element("div");
    nc_row.set_attribute("class", "perf-stat");
    let nc_label = scope.create_element("span");
    nc_label.set_attribute("class", "perf-stat-label");
    let t = scope.create_text("DOM nodes");
    nc_label.append_child(&t);
    nc_row.append_child(&nc_label);
    let nc_value = scope.create_element("span");
    nc_value.set_attribute("class", "perf-stat-value");
    scope.create_effect({
        let nc_value = nc_value.clone();
        let main_doc = main_doc.clone();
        move || {
            let _version = doc_version.get(); // subscribe to changes
            let doc = main_doc.0.borrow();
            let count = count_nodes_in_doc(&doc);
            nc_value.set_text(&format!("{}", count));
        }
    });
    nc_row.append_child(&nc_value);
    stats.append_child(&nc_row);

    container.append_child(&stats);
    container
}
