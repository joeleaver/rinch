//! A table's structure: its rows, row groups, cells, captions and columns,
//! and which boxes stand for a table.

use super::Row;
use super::Structure;
use crate::RinchDocument;
use crate::computed_style::values::DisplayValue;
use crate::computed_style::values::PositionValue;
use crate::computed_style::values::TablePart;
use crate::node::NodeTree;
use crate::node::RawNodeId;

/// Every element child of `id`, seeing through `display: contents` wrappers
/// that are not table parts.
pub(super) fn flat_children(tree: &NodeTree, id: RawNodeId, out: &mut Vec<RawNodeId>) {
    for &c in &tree.nodes[id].children {
        let n = &tree.nodes[c];
        if !n.is_element() {
            continue;
        }
        let cs = &n.computed_style;
        if cs.display == DisplayValue::Contents && cs.table_part == TablePart::None {
            flat_children(tree, c, out);
        } else if cs.table_part == TablePart::Other {
            // `display: none` on the tag is how a column box generates
            // nothing, so this precedes the check below.
            out.push(c);
        } else if cs.display != DisplayValue::None {
            out.push(c);
        }
    }
}

/// Whether `id` is a row group, a row or a cell: a part that needs a table.
fn is_row_part(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.nodes[id].computed_style.table_part.is_row_like()
        || tree.nodes[id].computed_style.table_part == TablePart::Cell
}

/// Whether `node` is a block (or inline-block) standing for a table
/// ([`RinchDocument::note_table_host`]).
pub(crate) fn is_host(node: &crate::node::Node) -> bool {
    node.computed_style.table_part == TablePart::Table
        && matches!(
            node.computed_style.display,
            DisplayValue::Block | DisplayValue::ListItem | DisplayValue::InlineBlock
        )
}

/// Whether `node` is a table box that sizes itself as a table (a
/// `display: table` or `inline-table` box with its table parts built, not a
/// block standing for an anonymous table, [`is_host`]): its insets, as an
/// absolutely positioned box, place it and do not size it (#2403).
pub(crate) fn is_sized_table(node: &crate::node::Node) -> bool {
    node.table_box.is_some() && !is_host(node)
}

/// The box `id`'s box sits in: its nearest ancestor that is not `display:
/// contents` (row groups and rows of a table included, which generate no
/// box in rinch).
pub(super) fn box_parent(tree: &NodeTree, id: RawNodeId) -> Option<RawNodeId> {
    let mut p = tree.nodes.get(id)?.parent?;
    while tree.nodes.get(p)?.computed_style.display == DisplayValue::Contents {
        p = tree.nodes[p].parent?;
    }
    Some(p)
}

/// Whether `id` is a block or inline-block whose in-flow children, seen through
/// `display: contents` wrappers, are all rows, row groups or cells, at least
/// one, with no text that shows. Stops at the first child that says no.
pub(super) fn qualifies_as_host(tree: &NodeTree, id: RawNodeId) -> bool {
    let cs = &tree.nodes[id].computed_style;
    if !matches!(
        cs.display,
        DisplayValue::Block | DisplayValue::ListItem | DisplayValue::InlineBlock
    ) || !matches!(cs.table_part, TablePart::None | TablePart::Table)
    {
        return false;
    }
    let mut any = false;
    all_row_parts(tree, id, &mut any) && any
}

fn all_row_parts(tree: &NodeTree, id: RawNodeId, any: &mut bool) -> bool {
    for &c in &tree.nodes[id].children {
        let n = &tree.nodes[c];
        if !n.is_element() {
            if n.text_content()
                .is_some_and(|t| !t.chars().all(char::is_whitespace))
            {
                return false;
            }
            continue;
        }
        let cs = &n.computed_style;
        if cs.display == DisplayValue::None
            || matches!(cs.position, PositionValue::Absolute | PositionValue::Fixed)
            || cs.table_part == TablePart::Other
        {
            continue;
        }
        if cs.display == DisplayValue::Contents && cs.table_part == TablePart::None {
            if !all_row_parts(tree, c, any) {
                return false;
            }
            continue;
        }
        if !is_row_part(tree, c) {
            return false;
        }
        *any = true;
    }
    true
}

/// A row's rows: itself, or, when none of its children is a table cell, one
/// row for each child, in the first column. CSS wraps a row's consecutive
/// children that are not cells in one anonymous cell, in the first column, so
/// they stack there; HTML email's phone layouts rely on it (`<th
/// style="display: block !important; width: 100% !important">` columns that
/// stack under 600px, in a table of one row, so the first column is all of
/// it). rinch has no anonymous cell box; a row of its own per child, in that
/// column, draws the same. (A row mixing cells and blocks keeps each in a
/// column of its own.)
fn row_of(tree: &NodeTree, row: RawNodeId, group: Option<RawNodeId>) -> Vec<Row> {
    let mut kids = Vec::new();
    flat_children(tree, row, &mut kids);
    kids.retain(|&c| {
        let cs = &tree.nodes[c].computed_style;
        cs.position != PositionValue::Absolute
            && cs.position != PositionValue::Fixed
            && cs.table_part != TablePart::Other
    });
    let blocks = !kids.is_empty()
        && kids
            .iter()
            .all(|&c| tree.nodes[c].computed_style.table_part != TablePart::Cell);
    if blocks && kids.len() > 1 {
        return kids
            .into_iter()
            .map(|c| Row {
                id: Some(row),
                group,
                cells: vec![c],
            })
            .collect();
    }
    vec![Row {
        id: Some(row),
        group,
        cells: kids,
    }]
}

pub(super) fn structure_of(tree: &NodeTree, table: RawNodeId) -> Structure {
    let mut s = Structure::default();
    let mut kids = Vec::new();
    flat_children(tree, table, &mut kids);
    let mut bare: Vec<RawNodeId> = Vec::new();
    for c in kids {
        let cs = &tree.nodes[c].computed_style;
        let part = cs.table_part;
        if !part.is_row_like() && part != TablePart::Caption && part != TablePart::Other {
            let out = matches!(cs.position, PositionValue::Absolute | PositionValue::Fixed);
            if !out {
                bare.push(c);
            }
            continue;
        }
        if !bare.is_empty() {
            s.body.push(Row {
                id: None,
                group: None,
                cells: std::mem::take(&mut bare),
            });
        }
        match part {
            TablePart::Row => s.body.extend(row_of(tree, c, None)),
            TablePart::RowGroup | TablePart::HeaderGroup | TablePart::FooterGroup => {
                let mut rows = Vec::new();
                flat_children(tree, c, &mut rows);
                let list = match part {
                    TablePart::HeaderGroup => &mut s.head,
                    TablePart::FooterGroup => &mut s.foot,
                    _ => &mut s.body,
                };
                // Bare cells in a group share one anonymous row.
                let mut cells = Vec::new();
                for r in rows {
                    if tree.nodes[r].computed_style.table_part == TablePart::Row {
                        if !cells.is_empty() {
                            list.push(Row {
                                id: None,
                                group: Some(c),
                                cells: std::mem::take(&mut cells),
                            });
                        }
                        list.extend(row_of(tree, r, Some(c)));
                    } else {
                        cells.push(r);
                    }
                }
                if !cells.is_empty() {
                    list.push(Row {
                        id: None,
                        group: Some(c),
                        cells,
                    });
                }
            }
            TablePart::Caption => {
                if cs.caption_bottom {
                    s.bottom_captions.push(c)
                } else {
                    s.top_captions.push(c)
                }
            }
            _ => s.columns.push(c),
        }
    }
    if !bare.is_empty() {
        s.body.push(Row {
            id: None,
            group: None,
            cells: bare,
        });
    }
    s
}

pub(super) fn span_attr(tree: &NodeTree, id: RawNodeId, name: &str) -> Option<usize> {
    let n = &tree.nodes[id];
    if !matches!(n.tag(), Some("td" | "th")) {
        return None;
    }
    n.attributes().get(name)?.trim().parse().ok()
}

impl RinchDocument {
    /// The table `node_id` lays out in: itself, or its nearest ancestor-or-self
    /// that is not `display: contents`, when that box is a table.
    pub(crate) fn table_of(tree: &NodeTree, node_id: RawNodeId) -> Option<RawNodeId> {
        let mut id = node_id;
        loop {
            let node = tree.nodes.get(id)?;
            if node.computed_style.display != DisplayValue::Contents {
                return (node.computed_style.table_part == TablePart::Table).then_some(id);
            }
            id = node.parent?;
        }
    }

    /// A block or inline-block whose in-flow children are all rows, row
    /// groups or cells (and no text) is laid out as the table CSS wraps them
    /// in (CSS 2.1 §17.2.1, "anonymous table objects"): email sets
    /// `display: block` on a `<table>` for phones, and `display:
    /// inline-block` on a `<table>` or a `<tr>` to centre a row of buttons
    /// or icons, and its cells stay side by side in Chrome. rinch has no
    /// anonymous box, so the block takes the table's part itself
    /// ([`is_host`]): it keeps its own width, as Chrome's block does, and its
    /// columns pack at its start as the anonymous table's would
    /// (`apply_table_style`).
    ///
    /// Not modelled: a block that mixes table parts with other content,
    /// which CSS wraps run by run; it lays out as before (each part where
    /// its own display puts it).
    ///
    /// Called as each node is cascaded. A block is marked when it is styled
    /// with its rows already styled, or when a row is styled under it; it
    /// gives the part up ([`Self::unhost`]) when it is restyled and no longer
    /// qualifies, and a rebuild checks again ([`Self::resolve_tables`]), so a
    /// row removed, added or restyled is seen too.
    pub(crate) fn note_table_host(&mut self, node_id: RawNodeId) {
        let cs = &self.tree.nodes[node_id].computed_style;
        if cs.table_part == TablePart::None {
            if qualifies_as_host(&self.tree, node_id) {
                self.tree.nodes[node_id]
                    .computed_style
                    .make_mut()
                    .table_part = TablePart::Table;
                self.owe_table(node_id);
                // The table it stands in, if any, now holds it as a cell.
                if let Some(p) = self.tree.nodes[node_id].parent {
                    self.note_table_children_changed(p);
                }
            } else if self.tree.nodes[node_id].table_box.is_some() {
                self.unhost(node_id);
            }
            return;
        }
        if !is_row_part(&self.tree, node_id) {
            return;
        }
        let mut id = node_id;
        let block = loop {
            let Some(p) = self.tree.nodes[id].parent else {
                return;
            };
            if self.tree.nodes[p].computed_style.display != DisplayValue::Contents {
                break p;
            }
            id = p;
        };
        let part = self.tree.nodes[block].computed_style.table_part;
        if part == TablePart::None && qualifies_as_host(&self.tree, block) {
            self.tree.nodes[block].computed_style.make_mut().table_part = TablePart::Table;
            self.owe_table(block);
        } else if is_host(&self.tree.nodes[block]) {
            self.owe_table(block);
        }
    }

    fn owe_table(&mut self, table: RawNodeId) {
        if self.tree.blocks.tables_owed.last() != Some(&table) {
            self.tree.blocks.tables_owed.push(table);
        }
        self.tree.invalidation.layout_dirty = true;
    }

    /// A block that stood for a table ([`Self::note_table_host`]) and no
    /// longer does: its part, its table box and its cells' places go, and
    /// each takes the Taffy style of its own computed values again.
    pub(super) fn unhost(&mut self, host: RawNodeId) {
        let node = &mut self.tree.nodes[host];
        if node.computed_style.table_part == TablePart::Table
            && matches!(
                node.computed_style.display,
                DisplayValue::Block | DisplayValue::ListItem | DisplayValue::InlineBlock
            )
        {
            node.computed_style.make_mut().table_part = TablePart::None;
        }
        let placed = node.table_box.take().map(|b| b.placed).unwrap_or_default();
        self.tree.blocks.tables.retain(|&t| t != host);
        self.show_blank_runs(host);
        for id in placed.into_iter().chain([host]) {
            let Some(n) = self.tree.nodes.get_mut(id) else {
                continue;
            };
            n.table_cell = None;
            self.rewrite_taffy_style(id);
        }
        self.tree.invalidation.layout_dirty = true;
        if let Some(p) = self.tree.nodes[host].parent {
            self.note_table_children_changed(p);
        }
    }

    /// Owe `parent`'s table a rebuild after its child list changed: neither a
    /// removal nor a move of an already-styled row restyles anything that
    /// would say so. Consecutive changes under one table are pushed once.
    ///
    /// A plain block is owed a look too: one that lost its last child that is
    /// not a row, or whose text went, may stand for a table now
    /// ([`Self::note_table_host`]); [`Self::resolve_tables`] checks.
    pub(crate) fn note_table_children_changed(&mut self, parent: RawNodeId) {
        let owed = Self::table_of(&self.tree, parent).or_else(|| {
            let cs = &self.tree.nodes.get_live(parent)?.computed_style;
            (cs.table_part == TablePart::None
                && matches!(
                    cs.display,
                    DisplayValue::Block | DisplayValue::ListItem | DisplayValue::InlineBlock
                ))
            .then_some(parent)
        });
        if let Some(table) = owed
            && self.tree.blocks.tables_owed.last() != Some(&table)
        {
            self.tree.blocks.tables_owed.push(table);
            self.tree.invalidation.layout_dirty = true;
        }
    }
}
