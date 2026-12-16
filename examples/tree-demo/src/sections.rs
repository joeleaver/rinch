//! The state-preservation tree (section 3) and the custom-render tree
//! (section 4).

use std::rc::Rc;

use rinch::prelude::*;

use crate::FileInfo;

// =============================================================================
// Section 3: State preservation tree with rename buttons
// =============================================================================

#[component]
pub(crate) fn state_preservation_tree(
    tree_data: Signal<Vec<TreeNodeData>>,
    tree_state: UseTreeReturn,
    renaming_node: Signal<Option<String>>,
) -> NodeHandle {
    // Custom renderer that adds a "Rename" button per leaf node
    let render_fn: RenderTreeNode = Rc::new(move |payload, scope| {
        let __scope = scope;
        let label_text = payload.node.label.clone();
        let has_children = payload.has_children;
        let node_value = payload.node_value.to_string();

        let rename_btn = if !has_children {
            let nv_for_handler = node_value.clone();
            let nv = node_value.clone();
            rsx! {
                button {
                    style: "font-size: var(--rinch-font-size-xs); padding: 2px 8px; border-radius: var(--rinch-radius-sm); border: 1px solid var(--rinch-color-gray-4); background: transparent; cursor: pointer;",
                    onclick: move || {
                        let current = renaming_node.get();
                        if current.as_deref() == Some(&nv_for_handler) {
                            renaming_node.set(None);
                        } else {
                            renaming_node.set(Some(nv_for_handler.clone()));
                        }
                    },
                    {|| {
                        let is_renaming = renaming_node.get().as_deref() == Some(&nv);
                        if is_renaming { "Done" } else { "Rename" }
                    }}
                }
            }
        } else {
            rsx! { span {} }
        };

        rsx! {
            div {
                style: "display: flex; justify-content: space-between; align-items: center; width: 100%; gap: 8px;",
                span { class: "rinch-tree__label", {label_text.as_str()} }
                {rename_btn}
            }
        }
    });

    let data_source_closure: Rc<dyn Fn() -> Vec<TreeNodeData>> = Rc::new(move || tree_data.get());

    rsx! {
        Tree {
            data: tree_data.get(),
            tree: Some(tree_state),
            data_source: Some(data_source_closure),
            render_node: Some(render_fn),
        }
    }
}

// =============================================================================
// Section 4: Custom renderer with file info
// =============================================================================

#[component]
pub(crate) fn custom_render_tree(
    tree_data: Signal<Vec<TreeNodeData>>,
    tree_state: UseTreeReturn,
) -> NodeHandle {
    let render_fn: RenderTreeNode = Rc::new(move |payload, scope| {
        let __scope = scope;
        let label_text = payload.node.label.clone();
        let has_children = payload.has_children;
        let meta_text = if !has_children {
            payload
                .node
                .downcast_payload::<FileInfo>()
                .map(|info| format!("{} \u{2014} {}", info.size, info.modified))
        } else {
            None
        };

        let meta_node = if let Some(text) = meta_text {
            rsx! {
                span {
                    style: "color: var(--rinch-color-dimmed); font-size: var(--rinch-font-size-xs);",
                    {text.as_str()}
                }
            }
        } else {
            rsx! { span {} }
        };

        rsx! {
            div {
                style: "display: flex; justify-content: space-between; align-items: center; width: 100%; gap: 16px;",
                span { class: "rinch-tree__label", {label_text.as_str()} }
                {meta_node}
            }
        }
    });

    let data_source_closure: Rc<dyn Fn() -> Vec<TreeNodeData>> = Rc::new(move || tree_data.get());

    rsx! {
        Tree {
            data: tree_data.get(),
            tree: Some(tree_state),
            data_source: Some(data_source_closure),
            render_node: Some(render_fn),
        }
    }
}
