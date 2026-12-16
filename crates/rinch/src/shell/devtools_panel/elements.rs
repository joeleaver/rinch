//! The Elements panel: the expandable DOM tree.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::reactive::Signal;

use super::tree::{build_tree_nodes_from_doc, collect_ancestors, flatten_tree};
use super::{make_el, make_text};
use crate::shell::devtools_store::{DevToolsStore, MainDocRef};

pub(super) fn render_elements_panel(scope: &mut RenderScope, store: DevToolsStore) -> NodeHandle {
    // Use Rc<RefCell> for expanded state to avoid re-entrancy panics.
    // A version signal triggers the effect to rebuild when expanded changes.
    let expanded: Rc<RefCell<HashSet<u64>>> = Rc::new(RefCell::new({
        let mut s = HashSet::new();
        s.insert(0);
        s
    }));
    let tree_version = Signal::new(0u64);

    let doc_version = store.doc_version;
    let selected_node_id = store.selected_node_id;
    let hovered_node_id = store.hovered_node_id;
    let main_doc = rinch_core::use_context::<MainDocRef>();

    let container = scope.create_element("div");
    container.set_attribute("style", "overflow: auto; flex: 1;");

    // Stash doc ref for creating nodes inside effects (DevTools document, not main)
    let doc_weak = scope.doc_weak();

    // Track the previous selected_node_id so we only auto-expand on changes.
    let prev_selected: Rc<RefCell<Option<u64>>> = Rc::new(RefCell::new(None));

    scope.create_effect({
        let container = container.clone();
        let doc = doc_weak.clone();
        let main_doc = main_doc.clone();
        let prev_selected = prev_selected.clone();
        let expanded = expanded.clone();
        move || {
            let _version = doc_version.get(); // subscribe to main doc changes
            let _tree_ver = tree_version.get(); // subscribe to expand/collapse
            let selected = selected_node_id.get();

            // Auto-expand ancestors when selection changes (e.g. from inspect click)
            if selected != *prev_selected.borrow() {
                *prev_selected.borrow_mut() = selected;
                if let Some(nid) = selected {
                    let ancestors = {
                        let d = main_doc.0.borrow();
                        collect_ancestors(&d, nid)
                    };
                    let mut exp = expanded.borrow_mut();
                    for ancestor in &ancestors {
                        exp.insert(*ancestor);
                    }
                }
            }

            let exp = expanded.borrow();

            // Read tree directly from main document
            let tree_data = {
                let d = main_doc.0.borrow();
                build_tree_nodes_from_doc(&d)
            };
            let rows = flatten_tree(&tree_data, &exp);
            drop(exp);

            // Discard, not remove (issue #719): these rows are rebuilt from
            // scratch below and nothing keeps a handle to the old ones.
            for child in container.children() {
                child.discard();
            }

            // Build rows
            for row in &rows {
                let row_div = make_el(&doc, "div");

                if selected == Some(row.id) {
                    row_div.set_attribute("class", "tree-row tree-row--selected");
                } else {
                    row_div.set_attribute("class", "tree-row");
                }

                row_div.set_attribute("style", &format!("padding-left: {}px;", row.depth * 16));

                // Click to select
                let row_id = row.id;
                let click_handler = rinch_core::events::register_handler(Rc::new(move || {
                    selected_node_id.set(Some(row_id));
                }));
                row_div.set_attribute("data-rid", &click_handler.0.to_string());

                // Hover
                let enter_handler = rinch_core::events::register_handler(Rc::new(move || {
                    hovered_node_id.set(Some(row_id));
                }));
                row_div.set_attribute("data-onenter", &enter_handler.0.to_string());

                let leave_handler = rinch_core::events::register_handler(Rc::new(move || {
                    hovered_node_id.set(None);
                }));
                row_div.set_attribute("data-onleave", &leave_handler.0.to_string());

                // Chevron
                let chevron = make_el(&doc, "span");
                chevron.set_attribute("class", "tree-chevron");
                if row.has_children {
                    let ch_text = if row.is_expanded {
                        "\u{25BC}"
                    } else {
                        "\u{25B6}"
                    };
                    let ch_label = make_text(&doc, ch_text);
                    chevron.append_child(&ch_label);

                    let node_id = row.id;
                    let expanded_ref = expanded.clone();
                    let ch_handler = rinch_core::events::register_handler(Rc::new(move || {
                        {
                            let mut exp = expanded_ref.borrow_mut();
                            if exp.contains(&node_id) {
                                exp.remove(&node_id);
                            } else {
                                exp.insert(node_id);
                            }
                        }
                        tree_version.update(|v| *v += 1);
                    }));
                    chevron.set_attribute("data-rid", &ch_handler.0.to_string());
                }
                row_div.append_child(&chevron);

                // Node label
                if row.is_text {
                    let text_span = make_el(&doc, "span");
                    text_span.set_attribute("class", "tree-text");
                    let preview: String = row
                        .text_preview
                        .as_deref()
                        .unwrap_or("")
                        .chars()
                        .take(60)
                        .collect();
                    let t = make_text(&doc, &format!("\"{}\"", preview));
                    text_span.append_child(&t);
                    row_div.append_child(&text_span);
                } else {
                    let tag_span = make_el(&doc, "span");
                    tag_span.set_attribute("class", "tree-tag");
                    let t = make_text(&doc, &format!("<{}", row.tag));
                    tag_span.append_child(&t);
                    row_div.append_child(&tag_span);

                    if let Some(id) = &row.id_attr {
                        let id_span = make_el(&doc, "span");
                        id_span.set_attribute("class", "tree-id");
                        let t = make_text(&doc, &format!(" id=\"{}\"", id));
                        id_span.append_child(&t);
                        row_div.append_child(&id_span);
                    }

                    if !row.classes.is_empty() {
                        let cls_span = make_el(&doc, "span");
                        cls_span.set_attribute("class", "tree-class");
                        let t = make_text(&doc, &format!(" .{}", row.classes.join(".")));
                        cls_span.append_child(&t);
                        row_div.append_child(&cls_span);
                    }

                    let close = make_el(&doc, "span");
                    close.set_attribute("class", "tree-tag");
                    let t = make_text(&doc, ">");
                    close.append_child(&t);
                    row_div.append_child(&close);

                    let layout_span = make_el(&doc, "span");
                    layout_span.set_attribute("class", "tree-layout");
                    let t = make_text(
                        &doc,
                        &format!(
                            "{:.0}x{:.0} @ ({:.0},{:.0})",
                            row.layout.2, row.layout.3, row.layout.0, row.layout.1
                        ),
                    );
                    layout_span.append_child(&t);
                    row_div.append_child(&layout_span);
                }

                container.append_child(&row_div);
            }

            // Scroll to the selected row
            if let Some(sel) = selected {
                if let Some(idx) = rows.iter().position(|r| r.id == sel) {
                    let row_height = 22.0;
                    let scroll_to = (idx as f64) * row_height;
                    container.set_scroll_top(scroll_to);
                }
            }
        }
    });

    container
}
