//! DevTools panel component — rendered in the separate DevTools window.
//!
//! Uses the raw `RenderScope` API directly because `rsx!` generates
//! `::rinch::core::` paths which don't resolve inside the `rinch` crate itself.
//!
//! Pull model: effects watch `doc_version` and read `MainDocRef` directly
//! from context to build the tree view and extract styles.

mod elements;
mod performance;
mod styles;
mod tree;

use std::cell::RefCell;
use std::rc::Weak;

use rinch_core::dom::{DomDocument, NodeHandle, RenderScope};

use super::devtools_store::{DevToolsStore, DevToolsTab, MainDocRef};
use elements::render_elements_panel;
use performance::render_performance_panel;
use styles::render_styles_panel;
use tree::count_nodes_in_doc;

/// Helper: create an element via a `Weak<RefCell<dyn DomDocument>>` ref.
fn make_el(doc: &Weak<RefCell<dyn DomDocument>>, tag: &str) -> NodeHandle {
    let d = doc.upgrade().expect("doc dropped");
    let id = d.borrow_mut().create_element(tag);
    NodeHandle::new(id, doc.clone())
}

/// Helper: create a text node via a `Weak<RefCell<dyn DomDocument>>` ref.
fn make_text(doc: &Weak<RefCell<dyn DomDocument>>, text: &str) -> NodeHandle {
    let d = doc.upgrade().expect("doc dropped");
    let id = d.borrow_mut().create_text(text);
    NodeHandle::new(id, doc.clone())
}

// ── Components ──────────────────────────────────────────────────────────────

/// Root component for the DevTools window.
pub fn devtools_root(scope: &mut RenderScope) -> NodeHandle {
    let store = rinch_core::use_store::<DevToolsStore>();

    let root = scope.create_element("div");
    root.set_attribute("class", "devtools-root");

    // Tab bar
    let tabbar = render_tab_bar(scope, store);
    root.append_child(&tabbar);

    // Toolbar
    let toolbar = render_toolbar(scope, store);
    root.append_child(&toolbar);

    // Panel content — three panels, show/hide based on tab
    let panel = scope.create_element("div");
    panel.set_attribute("class", "devtools-panel");

    let elements_node = render_elements_panel(scope, store);
    let styles_node = render_styles_panel(scope, store);
    let perf_node = render_performance_panel(scope, store);

    panel.append_child(&elements_node);
    panel.append_child(&styles_node);
    panel.append_child(&perf_node);

    // Show/hide panels based on active tab
    let active_tab = store.active_tab;
    scope.create_effect({
        let elements_node = elements_node.clone();
        let styles_node = styles_node.clone();
        let perf_node = perf_node.clone();
        move || {
            let tab = active_tab.get();
            let (e, s, p) = match tab {
                DevToolsTab::Elements => ("display: block;", "display: none;", "display: none;"),
                DevToolsTab::Styles => ("display: none;", "display: block;", "display: none;"),
                DevToolsTab::Performance => ("display: none;", "display: none;", "display: block;"),
            };
            elements_node.set_attribute("style", e);
            styles_node.set_attribute("style", s);
            perf_node.set_attribute("style", p);
        }
    });

    root.append_child(&panel);
    root
}

fn render_tab_bar(scope: &mut RenderScope, store: DevToolsStore) -> NodeHandle {
    let tabs: &[(&str, DevToolsTab)] = &[
        ("Elements", DevToolsTab::Elements),
        ("Styles", DevToolsTab::Styles),
        ("Performance", DevToolsTab::Performance),
    ];

    let container = scope.create_element("div");
    container.set_attribute("class", "devtools-tabbar");

    for &(label, tab) in tabs {
        let tab_div = scope.create_element("div");

        let active_tab = store.active_tab;
        scope.create_effect({
            let tab_div = tab_div.clone();
            move || {
                let cls = if active_tab.get() == tab {
                    "devtools-tab devtools-tab--active"
                } else {
                    "devtools-tab"
                };
                tab_div.set_attribute("class", cls);
            }
        });

        let handler_id = scope.register_handler({
            let active_tab = store.active_tab;
            move || active_tab.set(tab)
        });
        tab_div.set_attribute("data-rid", &handler_id.0.to_string());

        let text = scope.create_text(label);
        tab_div.append_child(&text);
        container.append_child(&tab_div);
    }

    container
}

fn render_toolbar(scope: &mut RenderScope, store: DevToolsStore) -> NodeHandle {
    let inspect_mode = store.inspect_mode;
    let doc_version = store.doc_version;
    let main_doc = rinch_core::use_context::<MainDocRef>();

    let toolbar = scope.create_element("div");
    toolbar.set_attribute("class", "devtools-toolbar");

    // Inspect button
    let inspect_btn = scope.create_element("div");
    scope.create_effect({
        let inspect_btn = inspect_btn.clone();
        move || {
            let cls = if inspect_mode.get() {
                "devtools-btn devtools-btn--active"
            } else {
                "devtools-btn"
            };
            inspect_btn.set_attribute("class", cls);
        }
    });
    let handler_id = scope.register_handler(move || store.toggle_inspect_mode());
    inspect_btn.set_attribute("data-rid", &handler_id.0.to_string());
    let btn_text = scope.create_text("Inspect");
    inspect_btn.append_child(&btn_text);
    toolbar.append_child(&inspect_btn);

    // Node count — reads directly from main document
    let count_span = scope.create_element("span");
    count_span.set_attribute(
        "style",
        "color: #808080; margin-left: auto; font-size: 11px;",
    );
    scope.create_effect({
        let count_span = count_span.clone();
        let main_doc = main_doc.clone();
        move || {
            let _version = doc_version.get(); // subscribe to changes
            let doc = main_doc.0.borrow();
            let count = count_nodes_in_doc(&doc);
            count_span.set_text(&format!("{} nodes", count));
        }
    });
    toolbar.append_child(&count_span);

    toolbar
}
