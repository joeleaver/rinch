//! Rendering rows, with and without a tree state.

use super::*;

// =============================================================================
// Render Functions
// =============================================================================

/// Render a single tree node with full reactive state.
pub(super) fn render_tree_node(
    __scope: &mut RenderScope,
    node: &TreeNodeData,
    level: usize,
    tree_state: UseTreeReturn,
    config: Rc<TreeConfig>,
) -> NodeHandle {
    let has_children = node.has_children();
    let node_value = node.value.clone();
    let expanded_signal = tree_state.expanded;

    // Create <li> wrapper
    let li = rinch_macros::rsx! { li { class: "rinch-tree__node" } };
    // The row's content box is the treeitem (it is what takes the keyboard,
    // so a screen reader announces the item and its state); the list item
    // around it is only structure.
    li.set_attribute("role", "none");
    li.set_attribute("data-value", &node.value);
    let content = render_row_content(__scope, node, level, tree_state, &config);
    li.append_child(&content);

    // Children — always render, toggle visibility with display:none
    if has_children {
        let children_ul = rinch_macros::rsx! { ul { class: "rinch-tree__subtree" } };
        children_ul.set_attribute("role", "group");
        // The group is the treeitem's, though it sits beside it in the DOM.
        let group_id = next_group_id();
        children_ul.set_attribute("id", &group_id);
        content.set_attribute("aria-owns", &group_id);

        // With guides the children sit in a box with their guide beside
        // them, and the box is what shows and hides.
        let shown = if config.guides {
            let wrap = rinch_macros::rsx! { div { class: "rinch-tree__subtree-wrap" } };
            let guide = rinch_macros::rsx! { div { class: "rinch-tree__guide" } };
            guide.set_attribute(
                "style",
                &format!(
                    "left: calc(var(--tree-level-offset) * {level} + var(--tree-guide-offset))"
                ),
            );
            wrap.append_child(&guide);
            wrap.append_child(&children_ul);
            wrap
        } else {
            children_ul.clone()
        };

        // Reactive display toggle — preserves all child DOM and Effects
        let children_ul_vis = shown.clone();
        let nv = node_value.clone();
        __scope.create_effect(rinch_core::leftovers::runs_again(move || {
            if expanded_signal.get().contains(&nv) {
                children_ul_vis.set_style("display", "");
            } else {
                children_ul_vis.set_style("display", "none");
            }
        }));

        // The children, keyed: this row's own list (`TreeConfig::rows`), read
        // again whenever the data is, so a child added, removed, moved or
        // changed is reconciled here and the rows above are left alone.
        let first: Vec<Row> = node.children.iter().cloned().map(Row).collect();
        let child_level = level + 1;
        let cfg = config.clone();
        let list_cfg = Rc::downgrade(&config);
        let version = config.rows_version;
        let nv = node_value.clone();
        let first = RefCell::new(Some(first));

        for_each_dom_typed(
            __scope,
            &children_ul,
            move || {
                let _ = version.get();
                // The first run draws what this row was drawn with; the index
                // may hold the same, or (a row drawn by a list below the root)
                // a newer read.
                if let Some(rows) = first.borrow_mut().take() {
                    return rows;
                }
                list_cfg
                    .upgrade()
                    .and_then(|cfg| cfg.rows.borrow().get(&nv).cloned())
                    .unwrap_or_default()
            },
            |row: &Row| row.0.value.clone(),
            move |row: Row, __scope: &mut RenderScope| {
                render_tree_node(__scope, &row.0, child_level, tree_state, cfg.clone())
            },
        );

        li.append_child(&shown);
    }

    li
}

/// Render a tree node without reactive state (fallback when no tree state provided).
#[allow(clippy::only_used_in_recursion)]
pub(super) fn render_tree_node_static(
    __scope: &mut RenderScope,
    node: &TreeNodeData,
    level: usize,
    config: &Rc<TreeConfig>,
) -> NodeHandle {
    let has_children = node.has_children();

    let li = rinch_macros::rsx! { li { class: "rinch-tree__node" } };
    li.set_attribute("role", "none");
    li.set_attribute("data-value", &node.value);

    let content = rinch_macros::rsx! { div {} };
    content.set_attribute("role", "treeitem");
    content.set_attribute("aria-level", &(level + 1).to_string());
    if node.disabled {
        content.set_attribute("aria-disabled", "true");
    }
    let base_class = if node.disabled {
        "rinch-tree__node-content rinch-tree__node-content--disabled"
    } else {
        "rinch-tree__node-content"
    };
    content.set_attribute("class", base_class);
    content.set_attribute(
        "style",
        &format!("padding-left: calc(var(--tree-level-offset) * {})", level),
    );
    content.set_attribute("tabindex", "0");

    if has_children {
        let chevron = rinch_macros::rsx! { span { class: "rinch-tree__chevron" } };
        let icon = crate::icons::chevron_right_dom(__scope);
        chevron.append_child(&icon);
        content.append_child(&chevron);
    } else {
        let spacer = rinch_macros::rsx! { span { class: "rinch-tree__spacer" } };
        content.append_child(&spacer);
    }

    if let Some(ref icon) = node.icon {
        let icon_wrapper = rinch_macros::rsx! { span { class: "rinch-tree__icon" } };
        let icon_el = render_tabler_icon(__scope, *icon, TablerIconStyle::Outline);
        icon_wrapper.append_child(&icon_el);
        content.append_child(&icon_wrapper);
    }

    let label = rinch_macros::rsx! { span { class: "rinch-tree__label", {node.label.clone()} } };
    content.append_child(&label);

    li.append_child(&content);

    if has_children {
        let children_ul = rinch_macros::rsx! { ul { class: "rinch-tree__subtree" } };
        children_ul.set_attribute("role", "group");
        let group_id = next_group_id();
        children_ul.set_attribute("id", &group_id);
        content.set_attribute("aria-owns", &group_id);

        for child in &node.children {
            let child_handle = render_tree_node_static(__scope, child, level + 1, config);
            children_ul.append_child(&child_handle);
        }

        li.append_child(&children_ul);
    }

    li
}
