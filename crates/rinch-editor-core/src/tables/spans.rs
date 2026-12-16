//! Chrome's `colspan`/`rowspan` limits, and the cap a load applies with them.

use super::*;

/// The largest `colspan` a loaded or pasted document keeps: Chrome's
/// (`td.colSpan` clamps to 1000), and what the HTML import reads (#1164).
pub const MAX_COLSPAN: i64 = 1000;

/// The largest `rowspan` a loaded or pasted document keeps: Chrome's
/// (`td.rowSpan` clamps to 65534), and what the HTML import reads (#1164).
pub const MAX_ROWSPAN: i64 = 65534;

/// `doc` with every table cell's `colspan` past [`MAX_COLSPAN`] and `rowspan`
/// past [`MAX_ROWSPAN`] cut to them — Chrome's limits, applied where a
/// document is *loaded* (#1214, #1244): `Schema::node_from_doc` and the
/// editor's own loads (`EditorHandle::new`, `load_doc`) call this, and the
/// HTML import reads both attributes the same way, so a load and a paste read
/// a table's spans alike. Nothing else is cut: like Chrome, a row is as wide
/// as its cells' spans add up to, and the [`TableMap`] over a very wide table
/// is bounded by [`grid_slot_budget`] instead. Edits are not capped: a command
/// may still widen a cell past 1000, one column at a time.
///
/// Before #1214 one `colspan = 3,000,000` cell made a 2-row table 2^21 columns
/// wide (the slot budget), and `addRowAfter` built a cell per column. A row of
/// 2,100 cells of 1000 is as wide; `addRowAfter` now copies the spans of the
/// row beside it (#1244), so it builds about 2,100 cells there.
///
/// Nothing is rebuilt that holds no such cell: with none, the result is
/// `doc` itself ([`Node::same_ref`]).
pub fn cap_spans(doc: &Node) -> Node {
    capped(doc).unwrap_or_else(|| doc.clone())
}

/// `node` with its spans capped, or `None` when none needed it.
fn capped(node: &Node) -> Option<Node> {
    if node.is_text() || node.is_textblock() || node.is_leaf() {
        return None;
    }
    let children = node.content().children();
    let mut out: Option<Vec<Node>> = None;
    for (i, child) in children.iter().enumerate() {
        if let Some(c) = capped(child) {
            out.get_or_insert_with(|| children[..i].to_vec()).push(c);
        } else if let Some(out) = out.as_mut() {
            out.push(child.clone());
        }
    }
    let over =
        |name: &str, max: i64| is_cell(node) && node.attrs().get_int(name).is_some_and(|v| v > max);
    let (wide, tall) = (over("colspan", MAX_COLSPAN), over("rowspan", MAX_ROWSPAN));
    if out.is_none() && !wide && !tall {
        return None;
    }
    let node = match out {
        Some(children) => node.copy_with_content(Fragment::from_children(children)),
        None => node.clone(),
    };
    if !wide && !tall {
        return Some(node);
    }
    let mut attrs = node.attrs().clone();
    if wide {
        attrs = attrs.with("colspan", AttrValue::Int(MAX_COLSPAN));
    }
    if tall {
        attrs = attrs.with("rowspan", AttrValue::Int(MAX_ROWSPAN));
    }
    Some(node.with_attrs(attrs))
}
