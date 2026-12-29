//! Writing a model node's or mark's attributes onto its host element, and
//! placing a host's children in order.

use super::*;

/// Create a host element and wrap it in a [`NodeHandle`]. `None` if the document
/// has been dropped.
pub(super) fn create_element(doc: &DocRef, tag: &str) -> Option<NodeHandle> {
    let d = doc.upgrade()?;
    let id = d.borrow_mut().create_element(tag);
    Some(NodeHandle::new(id, doc.clone()))
}

/// Create a host text node and wrap it in a [`NodeHandle`].
pub(super) fn create_text(doc: &DocRef, text: &str) -> Option<NodeHandle> {
    let d = doc.upgrade()?;
    let id = d.borrow_mut().create_text(text);
    Some(NodeHandle::new(id, doc.clone()))
}

/// Set the host element's attributes from `node`: a `data-pm-type` marker (its
/// schema type, a debugging/MCP/a11y aid) plus the node-specific attributes the
/// tag itself does not encode. Idempotent — clears attributes that no longer
/// apply, so an in-place update can't leave a stale `start`/`src`.
///
/// A node whose spec keeps an app's `data-*` attributes (`NodeSpec::data_attrs`)
/// gets each of them as itself; `old` is the node the host showed before an
/// in-place update, whose data attributes the new one no longer has are
/// removed. Only an app data attribute the node keeps is ever written or
/// removed ([`rinch_editor_core::app_data_attrs`]: unreserved, bounded in
/// number and size), so one can never overwrite or take away a name rinch
/// reserves (`data-pm-type`, `data-rid`, …).
pub(super) fn apply_element_attrs(dom: &NodeHandle, node: &Node, old: Option<&Node>) {
    apply_marker_attrs(dom, node, old);
    apply_type_attrs(dom, node);
}

/// The attributes every host of `node` carries, its own element or the `<span>`
/// a node view of an inline leaf is mounted in ([`apply_view_host_attrs`]): the
/// `data-pm-type` marker and the app's `data-*` attributes the node keeps.
fn apply_marker_attrs(dom: &NodeHandle, node: &Node, old: Option<&Node>) {
    dom.set_attribute("data-pm-type", node.type_name());
    let kept: Vec<(&str, &str)> = if node.node_type().spec().data_attrs {
        rinch_editor_core::app_data_attrs(node.attrs()).collect()
    } else {
        Vec::new()
    };
    if let Some(old) = old {
        for (name, _) in rinch_editor_core::app_data_attrs(old.attrs()) {
            if !kept.iter().any(|(k, _)| *k == name) {
                dom.remove_attribute(name);
            }
        }
    }
    for (name, value) in kept {
        dom.set_attribute(name, value);
    }
}

/// The `<span>` a node view of an inline leaf (a claimed `image`) is mounted in:
/// the marker and the app's data attributes, none of the picture's own (`src`,
/// `alt`, `width` belong to an `<img>`), and `display: inline-block`, so the
/// span is one atomic inline on its line, sized by the app's component.
pub(super) fn apply_view_host_attrs(dom: &NodeHandle, node: &Node, old: Option<&Node>) {
    apply_marker_attrs(dom, node, old);
    dom.set_style("display", "inline-block");
}

/// The attributes `node`'s type writes on its own element (an `<img>`'s source, a
/// list's `start`, a table's grid, …).
fn apply_type_attrs(dom: &NodeHandle, node: &Node) {
    match node.type_name() {
        "image" => {
            // The source the picture is loaded from: the node's `src`, unless
            // the app chose another from its attrs (`set_image_source`).
            dom.set_attribute("src", &crate::images::image_source(node.attrs()));
            match node.attrs().get_str("alt") {
                Some(alt) if !alt.is_empty() => dom.set_attribute("alt", alt),
                _ => dom.remove_attribute("alt"),
            }
            // A presentational hint, as HTML's own: an author `width` rule
            // (or `max-width`) still wins, and the height follows the
            // picture's aspect ratio.
            match node.attrs().get_int("width") {
                Some(width) if width > 0 => dom.set_attribute(
                    "width",
                    &width.min(rinch_editor_core::IMAGE_MAX_WIDTH).to_string(),
                ),
                _ => dom.remove_attribute("width"),
            }
        }
        "ordered_list" => match node.attrs().get_int("start") {
            Some(start) if start != 1 => dom.set_attribute("start", &start.to_string()),
            _ => dom.remove_attribute("start"),
        },
        // A table is laid out as a CSS grid (the default stylesheet sets
        // `display: grid` on `<table>` and `display: contents` on `<tr>`, so the
        // cells are the grid's items). The column count is data-dependent, so the
        // view writes it inline. A cell's span is not written here: it is its
        // rectangle in the table's map, which the table writes for every cell
        // (`ViewDesc::sync_table_spans`, #1182).
        "table" => {
            let cols = rinch_editor_core::tables::column_count(node).max(1);
            dom.set_style(
                "grid-template-columns",
                &format!("repeat({cols}, minmax(0, 1fr))"),
            );
        }
        // A task item carries its checkbox state out as `data-checked` so the default
        // stylesheet can render a ticked vs empty box (task_item has no native HTML tag,
        // so the box is a `::before` keyed off this attribute). Always reset when false.
        "task_item" => match node.attrs().get_bool("checked") {
            Some(true) => dom.set_attribute("data-checked", "true"),
            _ => dom.remove_attribute("data-checked"),
        },
        // The indent level (set by the indent / outdent commands) renders as a left
        // margin, `--rinch-editor-indent-step` (2em) per level. At level 0 nothing
        // is written and a previous value is taken off (#2210): as in Chrome,
        // where a block carries no inline style until a command gives it one, the
        // app's stylesheet decides an unindented block's margin.
        "paragraph" | "heading" => {
            let indent = node.attrs().get_int("indent").unwrap_or(0).max(0);
            if indent > 0 {
                dom.set_style(
                    "margin-left",
                    &format!("calc(var(--rinch-editor-indent-step, 2em) * {indent})"),
                );
            } else {
                dom.remove_style("margin-left");
            }
            // Horizontal alignment: an alignment the block holds is written,
            // `left` included (the align-left command stores it), so it holds
            // inside a `th`, in an RTL editor and against an app's rules. An
            // unset alignment takes a previous value off rather than writing
            // `text-align: left` (#2210), so the app's stylesheet (a justified
            // body, a centred `h1`) and the inherited `start` of an RTL editor
            // decide it, as they do in Chrome.
            match node.attrs().get_str("text_align") {
                Some(a @ ("left" | "center" | "right" | "justify")) => {
                    dom.set_style("text-align", a)
                }
                _ => dom.remove_style("text-align"),
            }
        }
        _ => {}
    }
}

/// Set a mark wrapper element's attributes: a `data-pm-mark` marker plus the
/// attr-bearing specials (`link` → `href`/`title`/`target`+`rel`, `text_color` →
/// inline `color`, `highlight` → inline `background-color`). Mirrors the
/// schema-driven copy-out HTML in `serialize::html`.
pub(super) fn apply_mark_attrs(dom: &NodeHandle, mark: &Mark) {
    dom.set_attribute("data-pm-mark", mark.type_name());
    match mark.type_name() {
        "link" => {
            dom.set_attribute("href", mark.attrs.get_str("href").unwrap_or(""));
            if let Some(title) = mark.attrs.get_str("title").filter(|t| !t.is_empty()) {
                dom.set_attribute("title", title);
            }
            if let Some(target) = mark.attrs.get_str("target").filter(|t| !t.is_empty()) {
                dom.set_attribute("target", target);
                if target != "_self" {
                    // Guard against reverse-tabnabbing, as copy-out HTML does.
                    dom.set_attribute("rel", "noopener noreferrer");
                }
            }
        }
        "text_color" => {
            if let Some(color) = mark.attrs.get_str("color").filter(|c| !c.is_empty()) {
                dom.set_style("color", color);
            }
        }
        "highlight" => {
            if let Some(color) = mark.attrs.get_str("color").filter(|c| !c.is_empty()) {
                dom.set_style("background-color", color);
            }
        }
        // An app's own mark (`MarkSpan`).
        _ => {
            for (name, value) in mark_span_attrs(mark).unwrap_or_default() {
                dom.set_attribute(name, &value);
            }
        }
    }
}

/// Put `want` in `host`, in that order, moving each node only when it is not
/// already where it goes. Nodes of `host` that `want` does not name (one
/// another container takes; a wrapper about to be discarded; a box the host
/// generated itself) are stepped over, not touched.
pub(super) fn place_children(host: &NodeHandle, want: &[NodeHandle]) {
    let actual = host.children();
    let wanted: HashSet<u64> = want.iter().map(|n| n.node_id().0).collect();
    let mut placed: HashSet<u64> = HashSet::with_capacity(want.len());
    let mut i = 0usize;
    for node in want {
        while actual
            .get(i)
            .is_some_and(|a| !wanted.contains(&a.node_id().0) || placed.contains(&a.node_id().0))
        {
            i += 1;
        }
        let id = node.node_id().0;
        placed.insert(id);
        match actual.get(i) {
            Some(a) if a.node_id().0 == id => i += 1,
            Some(a) => host.insert_before(node, a),
            None => host.append_child(node),
        }
    }
}
