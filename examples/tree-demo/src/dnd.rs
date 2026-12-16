//! The drag-and-drop tree (section 5): reordering and reparenting.

use rinch::prelude::*;
use rinch_tabler_icons::{TablerIcon, TablerIconStyle, render_tabler_icon};

// =============================================================================
// Section 5: Drag-and-drop tree with reordering & reparenting
// =============================================================================

/// Simplified tree node for the DnD demo.
#[derive(Clone, Debug, PartialEq)]
struct DndNode {
    id: String,
    label: String,
    icon: TablerIcon,
    is_folder: bool,
    children: Vec<DndNode>,
}

impl DndNode {
    fn file(id: &str, label: &str) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: TablerIcon::Code,
            is_folder: false,
            children: vec![],
        }
    }
    fn folder(id: &str, label: &str, children: Vec<DndNode>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: TablerIcon::Folder,
            is_folder: true,
            children,
        }
    }
}

/// What's being dragged: a node ID.
#[derive(Clone, Debug)]
struct TreeDragData {
    node_id: String,
}

/// Remove a node by ID from the tree, returning it if found.
fn remove_node(nodes: &mut Vec<DndNode>, id: &str) -> Option<DndNode> {
    if let Some(pos) = nodes.iter().position(|n| n.id == id) {
        return Some(nodes.remove(pos));
    }
    for node in nodes.iter_mut() {
        if let Some(found) = remove_node(&mut node.children, id) {
            return Some(found);
        }
    }
    None
}

/// Check if `target_id` is a descendant of the node with `ancestor_id`.
fn is_descendant(nodes: &[DndNode], ancestor_id: &str, target_id: &str) -> bool {
    for node in nodes {
        if node.id == ancestor_id {
            return contains_id(&node.children, target_id);
        }
        if is_descendant(&node.children, ancestor_id, target_id) {
            return true;
        }
    }
    false
}

fn contains_id(nodes: &[DndNode], id: &str) -> bool {
    for node in nodes {
        if node.id == id || contains_id(&node.children, id) {
            return true;
        }
    }
    false
}

/// Insert a node before `before_id` in the tree. Returns true if inserted.
fn insert_before(nodes: &mut Vec<DndNode>, before_id: &str, to_insert: DndNode) -> bool {
    if let Some(pos) = nodes.iter().position(|n| n.id == before_id) {
        nodes.insert(pos, to_insert);
        return true;
    }
    for node in nodes.iter_mut() {
        if insert_before(&mut node.children, before_id, to_insert.clone()) {
            return true;
        }
    }
    false
}

/// Insert a node as a child of `parent_id` (appended at end).
fn insert_into_folder(nodes: &mut [DndNode], parent_id: &str, to_insert: DndNode) -> bool {
    for node in nodes.iter_mut() {
        if node.id == parent_id && node.is_folder {
            node.children.push(to_insert);
            return true;
        }
        if insert_into_folder(&mut node.children, parent_id, to_insert.clone()) {
            return true;
        }
    }
    false
}

fn initial_dnd_tree() -> Vec<DndNode> {
    vec![
        DndNode::folder(
            "components",
            "components",
            vec![
                DndNode::file("button.rs", "button.rs"),
                DndNode::file("input.rs", "input.rs"),
                DndNode::file("modal.rs", "modal.rs"),
            ],
        ),
        DndNode::folder(
            "utils",
            "utils",
            vec![
                DndNode::file("helpers.rs", "helpers.rs"),
                DndNode::file("format.rs", "format.rs"),
            ],
        ),
        DndNode::file("app.rs", "app.rs"),
        DndNode::file("main.rs", "main.rs"),
    ]
}

#[component]
pub(crate) fn dnd_tree_section() -> NodeHandle {
    let tree = Signal::new(initial_dnd_tree());
    let drag_ctx = DragContext::<TreeDragData>::new();
    let drop_target = Signal::new(Option::<String>::None);
    let expanded = Signal::new(
        vec!["components".to_string(), "utils".to_string()]
            .into_iter()
            .collect::<std::collections::HashSet<String>>(),
    );

    // Status line showing last action
    let status = Signal::new(String::new());

    let icon_reset = render_tabler_icon(__scope, TablerIcon::Refresh, TablerIconStyle::Outline);

    rsx! {
        Stack { gap: "md",

            // Toolbar
            Group { gap: "sm", align: "center",
                Button {
                    variant: "light",
                    size: "xs",
                    onclick: move || {
                        tree.set(initial_dnd_tree());
                        status.set("Reset to initial state".into());
                    },
                    {icon_reset}
                    " Reset"
                }
                Text { size: "xs", color: "dimmed",
                    {|| status.get()}
                }
            }

            Divider {}

            // The tree
            div { style: "min-height: 100px;",
                {dnd_tree_nodes(__scope, tree, drag_ctx, drop_target, expanded, status, 0)}
            }
        }
    }
}

/// Render a list of DnD tree nodes at a given nesting level.
#[component]
fn dnd_tree_nodes(
    tree: Signal<Vec<DndNode>>,
    drag_ctx: DragContext<TreeDragData>,
    drop_target: Signal<Option<String>>,
    expanded: Signal<std::collections::HashSet<String>>,
    status: Signal<String>,
    level: usize,
) -> NodeHandle {
    rsx! {
        div { style: "display: flex; flex-direction: column;",
            for node in tree.get() {
                {dnd_tree_node(
                    __scope, tree, drag_ctx, drop_target, expanded, status,
                    node.clone(), level,
                )}
            }
        }
    }
}

/// Render a single DnD tree node with drag source + drop target.
/// Uses imperative DOM construction to avoid issues with reactive `if` closures
/// capturing non-Copy types like String and NodeHandle.
#[allow(clippy::too_many_arguments)]
#[component]
fn dnd_tree_node(
    tree: Signal<Vec<DndNode>>,
    drag_ctx: DragContext<TreeDragData>,
    drop_target: Signal<Option<String>>,
    expanded: Signal<std::collections::HashSet<String>>,
    status: Signal<String>,
    node: DndNode,
    level: usize,
) -> NodeHandle {
    let node_id = node.id.clone();
    let is_folder = node.is_folder;

    // Pre-render the chevron/spacer and icon before rsx
    let chevron_or_spacer = if is_folder {
        let chevron_icon =
            render_tabler_icon(__scope, TablerIcon::ChevronRight, TablerIconStyle::Outline);
        let nid = node_id.clone();
        let nid2 = node_id.clone();
        rsx! {
            span {
                style: {
                    let nid = nid.clone();
                    move || {
                        let is_expanded = expanded.get().contains(&nid);
                        let rotation = if is_expanded { "90" } else { "0" };
                        format!(
                            "display: flex; width: 18px; height: 18px; cursor: pointer; \
                             transform: rotate({rotation}deg); transition: transform 0.15s;",
                        )
                    }
                },
                onclick: move || {
                    expanded.update(|set| {
                        if set.contains(&nid2) {
                            set.remove(&nid2);
                        } else {
                            set.insert(nid2.clone());
                        }
                    });
                },
                {chevron_icon}
            }
        }
    } else {
        rsx! { span { style: "width: 18px; height: 18px;" } }
    };

    let icon_color = if is_folder {
        "var(--rinch-color-yellow-6)"
    } else {
        "var(--rinch-color-blue-6)"
    };
    let icon_style = format!("display: flex; color: {};", icon_color);
    let icon_el = render_tabler_icon(__scope, node.icon, TablerIconStyle::Outline);
    let node_label = node.label.clone();

    // Build the row with rsx using drag attributes
    let row = {
        let nid_start = node_id.clone();
        let nid_drop = node_id.clone();
        let label_drop = node.label.clone();
        let nid_enter = node_id.clone();
        let nid_leave = node_id.clone();
        let nid_style = node_id.clone();

        rsx! {
            div {
                draggable: "true",
                style: {
                    let nid = nid_style.clone();
                    move || {
                        let is_target = drop_target.get().as_deref() == Some(nid.as_str());
                        let is_dragged =
                            drag_ctx.is_active() && drag_ctx.get().map(|d| d.node_id) == Some(nid.clone());
                        let pad_left = level as u32 * 20;
                        let bg = if is_target && is_folder {
                            "var(--rinch-color-blue-1)"
                        } else {
                            "transparent"
                        };
                        let border_top = if is_target && !is_folder {
                            "2px solid var(--rinch-color-blue-5)"
                        } else {
                            "2px solid transparent"
                        };
                        let opacity = if is_dragged { "0.4" } else { "1.0" };
                        format!(
                            "display: flex; align-items: center; gap: 4px; padding: 4px 8px 4px {pad_left}px; \
                             cursor: grab; opacity: {opacity}; background: {bg}; border-top: {border_top}; \
                             border-radius: var(--rinch-radius-xs); transition: background 0.1s;",
                        )
                    }
                },
                ondragstart: {
                    let nid = nid_start.clone();
                    move || {
                        drag_ctx.set(TreeDragData {
                            node_id: nid.clone(),
                        });
                    }
                },
                ondragend: move || {
                    drag_ctx.clear();
                    drop_target.set(None);
                },
                ondrop: {
                    let nid = nid_drop.clone();
                    let label = label_drop.clone();
                    move || {
                        drop_target.set(None);
                        if let Some(drag_data) = drag_ctx.take() {
                            if drag_data.node_id == nid {
                                return;
                            }
                            tree.update(|data| {
                                if is_descendant(data, &drag_data.node_id, &nid) {
                                    return;
                                }
                                if let Some(dragged) = remove_node(data, &drag_data.node_id) {
                                    let dragged_label = dragged.label.clone();
                                    if is_folder {
                                        if insert_into_folder(data, &nid, dragged) {
                                            expanded.update(|set| {
                                                set.insert(nid.clone());
                                            });
                                            status.set(format!("Moved '{}' into '{}'", dragged_label, label));
                                        }
                                    } else if insert_before(data, &nid, dragged) {
                                        status.set(format!("Moved '{}' before '{}'", dragged_label, label));
                                    }
                                }
                            });
                        }
                    }
                },
                ondragenter: {
                    let nid = nid_enter.clone();
                    move || {
                        drop_target.set(Some(nid.clone()));
                    }
                },
                ondragleave: {
                    let nid = nid_leave.clone();
                    move || {
                        if drop_target.get().as_deref() == Some(nid.as_str()) {
                            drop_target.set(None);
                        }
                    }
                },
                {chevron_or_spacer}
                span { style: {icon_style.as_str()}, {icon_el} }
                span { style: "font-size: var(--rinch-font-size-sm);", {node_label.as_str()} }
            }
        }
    };

    // Children container (folders only)
    let children_node = if is_folder && !node.children.is_empty() {
        let nid_for_vis = node_id.clone();
        let nid_for_sync = node_id.clone();
        let children_container = rsx! { div {} };
        {
            let vis = children_container.clone();
            __scope.create_effect(move || {
                if expanded.get().contains(&nid_for_vis) {
                    vis.set_attribute("style", "display: flex; flex-direction: column;");
                } else {
                    vis.set_attribute("style", "display: none;");
                }
            });
        }

        // Build children signal and keep in sync with tree changes
        let children_data = Signal::new(node.children.clone());
        let nid = nid_for_sync;
        __scope.create_effect(move || {
            fn find_children(nodes: &[DndNode], id: &str) -> Vec<DndNode> {
                for n in nodes {
                    if n.id == id {
                        return n.children.clone();
                    }
                    let result = find_children(&n.children, id);
                    if !result.is_empty() {
                        return result;
                    }
                }
                vec![]
            }
            children_data.set(find_children(&tree.get(), &nid));
        });

        // Render children with for_each_dom_typed
        rinch::core::for_each_dom_typed(
            __scope,
            &children_container,
            move || children_data.get(),
            |child: &DndNode| child.id.clone(),
            move |child: DndNode, scope: &mut RenderScope| {
                dnd_tree_node(
                    scope,
                    tree,
                    drag_ctx,
                    drop_target,
                    expanded,
                    status,
                    child,
                    level + 1,
                )
            },
        );

        children_container
    } else {
        rsx! { span {} }
    };

    rsx! {
        div {
            data-value: {node_id.as_str()},
            {row}
            {children_node}
        }
    }
}
