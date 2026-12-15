//! Tables: `<table>`, and a run of table parts with no `<table>` around them.

use super::*;

/// How many empty cells may be added for each cell written, to make bare
/// table parts a rectangle ([`HtmlParser::pad_rows`]).
const PAD_CELLS_PER_CELL: usize = 8;

/// The empty cells that may be added whatever the number written.
const PAD_CELLS_FLOOR: usize = 16;

/// A table cell parsed but not yet built: its `rowspan` can be `0`, "to the end
/// of the row group", which only the whole group resolves
/// ([`HtmlParser::build_row_group`]).
struct PendingCell<'a> {
    pub(in crate::serialize::html) node_type: &'a NodeType,
    pub(in crate::serialize::html) colspan: u32,
    /// `0` spans to the end of the row group.
    pub(in crate::serialize::html) rowspan: u32,
    pub(in crate::serialize::html) content: Fragment,
}

impl<'a> HtmlParser<'a> {
    /// A table from `parts`: the children of a `<table>` (`whole`), or a run
    /// of table parts with no `<table>` around them — cells are one row, rows
    /// the rows of one table — which is how a browser reads them where a
    /// table's content is expected, and what another editor puts on the
    /// clipboard for part of a table.
    ///
    /// The table comes last. Before it come the blocks of everything in
    /// `parts` that has no place in a table (text and elements directly in
    /// the table, a row group or a row), which a browser moves in front of
    /// the table too, and then its captions. With no row at all there is no
    /// table, unless it is a `<table>` with nothing in it, which reads as one
    /// empty cell.
    pub(in crate::serialize::html) fn build_table(
        &self,
        types: &TableTypes<'a>,
        parts: &[&ParsedNode],
        whole: bool,
    ) -> Result<Vec<Node>, ReadError> {
        let mut outside: Vec<&ParsedNode> = Vec::new();
        let mut captions: Vec<&ParsedNode> = Vec::new();
        let rows = self.parse_table_rows(types, parts, &mut outside, &mut captions)?;
        let blocks = self.table_outside_blocks(&outside, &captions)?;
        self.table_after(types, rows, blocks, whole)
    }

    /// The blocks a table's parts hold that have no place in it: what is
    /// `outside` its cells, then its `captions`.
    fn table_outside_blocks(
        &self,
        outside: &[&ParsedNode],
        captions: &[&ParsedNode],
    ) -> Result<Vec<Node>, ReadError> {
        let mut blocks = self
            .parse_block_refs(outside, None, &[], LineEnd::Closed)?
            .blocks;
        for caption in captions {
            if let ParsedNode::Element { children, .. } = caption {
                blocks.extend(self.parse_blocks(children)?);
            }
        }
        Ok(blocks)
    }

    /// What [`Self::build_table`] gives for the `rows` read, after the
    /// `blocks` read beside them.
    fn table_after(
        &self,
        types: &TableTypes<'a>,
        mut rows: Vec<Node>,
        mut blocks: Vec<Node>,
        whole: bool,
    ) -> Result<Vec<Node>, ReadError> {
        if rows.is_empty() {
            if !whole || !blocks.is_empty() {
                return Ok(blocks);
            }
            // `table > table_row+` must be non-empty.
            rows.push(self.empty_table_row(types)?);
        }
        let mut table = self.make_node(types.table, Attrs::new(), Fragment::from_children(rows))?;
        if !whole {
            table = self.pad_rows(types, table)?;
        }
        blocks.push(table);
        Ok(blocks)
    }

    /// A table made of parts that had no `<table>` around them: fill the
    /// slots no cell covers with empty cells, as a browser renders them, so
    /// that the table made up for them is a rectangle.
    ///
    /// Only when that takes no more than [`PAD_CELLS_PER_CELL`] empty cells
    /// for each cell the markup wrote (or [`PAD_CELLS_FLOOR`]): a span claims
    /// slots without writing them, so a few bytes can ask for a grid of any
    /// size, and what a paste costs must stay in proportion to the paste.
    /// Past that the rows are left as written. The grid is not laid out at
    /// all when the spans cannot cover enough of it.
    fn pad_rows(&self, types: &TableTypes<'a>, table: Node) -> Result<Node, ReadError> {
        let rows = table.content().children();
        let (mut cells, mut covered) = (0usize, 0usize);
        for row in rows {
            for cell in row.content().children() {
                let span = |name: &str| {
                    usize::try_from(cell.attrs().get_int(name).unwrap_or(1).max(1))
                        .unwrap_or(usize::MAX)
                };
                cells += 1;
                covered = covered.saturating_add(
                    span("colspan").saturating_mul(span("rowspan").min(rows.len())),
                );
            }
        }
        let allowed = (cells * PAD_CELLS_PER_CELL).max(PAD_CELLS_FLOOR);
        let slots = crate::tables::column_count(&table).saturating_mul(rows.len());
        if slots.saturating_sub(covered) > allowed {
            return Ok(table);
        }
        let holes = crate::tables::row_holes(&table);
        let total: usize = holes.iter().sum();
        if total == 0 || total > allowed {
            return Ok(table);
        }
        let filler = self
            .empty_table_row(types)?
            .content()
            .children()
            .first()
            .cloned();
        let Some(filler) = filler else {
            return Ok(table);
        };
        let mut rows = Vec::with_capacity(holes.len());
        for (row, short) in table.content().children().iter().zip(holes) {
            if short == 0 {
                rows.push(row.clone());
                continue;
            }
            let mut cells = row.content().children().to_vec();
            cells.extend(std::iter::repeat_n(filler.clone(), short));
            rows.push(row.copy_with_content(Fragment::from_children(cells)));
        }
        Ok(table.copy_with_content(Fragment::from_children(rows)))
    }

    /// Parse table parts into `table_row` nodes, transparently descending
    /// through `<thead>`/`<tbody>`/`<tfoot>` wrappers. A run of cells with no
    /// `<tr>` is a row. Rows with no cells are dropped. What is neither a
    /// part nor in a cell goes to `outside`, and `<caption>`s to `captions`.
    ///
    /// Each wrapper, and each run of bare `<tr>`s (which the HTML parser wraps
    /// in an implicit `<tbody>`), is a **row group**: a `rowspan="0"` spans to
    /// the end of its group, so a group's rows are collected before any is
    /// built (#1164).
    fn parse_table_rows<'n>(
        &self,
        types: &TableTypes<'a>,
        parts: &[&'n ParsedNode],
        outside: &mut Vec<&'n ParsedNode>,
        captions: &mut Vec<&'n ParsedNode>,
    ) -> Result<Vec<Node>, ReadError> {
        let mut rows = Vec::new();
        let mut group: Vec<Vec<PendingCell<'a>>> = Vec::new();
        // Cells directly in the table: a row with no `<tr>`.
        let mut loose_cells: Vec<&'n ParsedNode> = Vec::new();
        for (index, part) in parts.iter().copied().enumerate() {
            step();
            let ParsedNode::Element { tag, children, .. } = part else {
                if matches!(part, ParsedNode::Text(t) if !t.trim().is_empty()) {
                    outside.push(part);
                }
                continue;
            };
            if is_dropped(tag) {
                continue;
            }
            match tag.as_str() {
                "td" | "th" => loose_cells.push(part),
                "caption" => captions.push(part),
                "col" => {}
                "colgroup" => outside.extend(children.iter().filter(|c| {
                    !matches!(c, ParsedNode::Element { tag, .. } if tag == "col")
                        && !matches!(c, ParsedNode::Text(t) if t.trim().is_empty())
                })),
                "tr" => self.read_table_row(types, children, outside, &mut group)?,
                "thead" | "tbody" | "tfoot" => {
                    rows.extend(self.build_row_group(types, std::mem::take(&mut group))?);
                    self.read_row_group(types, children, outside, captions, &mut rows)?;
                }
                _ => outside.push(part),
            }
            // A run of bare cells ends at whatever is not a cell.
            let run_goes_on = matches!(tag.as_str(), "td" | "th")
                && parts[index + 1..]
                    .iter()
                    .find(|next| !matches!(next, ParsedNode::Text(t) if t.trim().is_empty()))
                    .is_some_and(
                        |next| matches!(next, ParsedNode::Element { tag, .. } if tag == "td" || tag == "th"),
                    );
            if !loose_cells.is_empty() && !run_goes_on {
                self.read_cells(types, &loose_cells, outside, &mut group)?;
                loose_cells.clear();
            }
        }
        rows.extend(self.build_row_group(types, group)?);
        Ok(rows)
    }

    /// A `<tr>`: a row of `group` when it has a cell.
    fn read_table_row<'n>(
        &self,
        types: &TableTypes<'a>,
        children: &'n [ParsedNode],
        outside: &mut Vec<&'n ParsedNode>,
        group: &mut Vec<Vec<PendingCell<'a>>>,
    ) -> Result<(), ReadError> {
        self.read_cells(types, &refs(children), outside, group)
    }

    /// A row of `cells`, added to `group` when it has a cell.
    fn read_cells<'n>(
        &self,
        types: &TableTypes<'a>,
        cells: &[&'n ParsedNode],
        outside: &mut Vec<&'n ParsedNode>,
        group: &mut Vec<Vec<PendingCell<'a>>>,
    ) -> Result<(), ReadError> {
        let cells = self.parse_table_cells(types, cells, outside)?;
        if !cells.is_empty() {
            group.push(cells);
        }
        Ok(())
    }

    /// A `<thead>`, `<tbody>` or `<tfoot>`: its rows, added to `rows`.
    fn read_row_group<'n>(
        &self,
        types: &TableTypes<'a>,
        children: &'n [ParsedNode],
        outside: &mut Vec<&'n ParsedNode>,
        captions: &mut Vec<&'n ParsedNode>,
        rows: &mut Vec<Node>,
    ) -> Result<(), ReadError> {
        let group = self.parse_table_rows(types, &refs(children), outside, captions)?;
        rows.extend(group);
        Ok(())
    }

    /// Build one row group's `table_row`s, cutting each cell to the grid
    /// Chrome 153 lays out (#1164, #1176):
    ///
    /// - A `rowspan` reaches at most the group's last row, and `rowspan="0"`
    ///   is exactly that (the model has no "to the end" span; every span is
    ///   at least 1). Chrome cuts a span at the end of its row group, so a
    ///   `rowspan="3"` in a one-row `<tbody>` spans one row there too.
    /// - A row is as wide as its spans add up to, as in Chrome (#1244): a
    ///   `colspan` is cut only at Chrome's 1000, where it was read. A load
    ///   reads spans the same way ([`crate::tables::cap_spans`]), so a paste and a
    ///   load give the same table. A very wide grid is bounded where it is
    ///   mapped ([`crate::tables::grid_slot_budget`]), and adding a row beside it
    ///   copies its neighbour's spans rather than making a cell per column.
    fn build_row_group(
        &self,
        types: &TableTypes<'a>,
        group: Vec<Vec<PendingCell<'a>>>,
    ) -> Result<Vec<Node>, ReadError> {
        let len = group.len();
        let mut rows = Vec::with_capacity(len);
        for (r, cells) in group.into_iter().enumerate() {
            let rows_left = len - r;
            let cells = cells
                .into_iter()
                .map(|cell| {
                    let rowspan = match cell.rowspan as usize {
                        0 => rows_left,
                        n => n.min(rows_left),
                    };
                    let attrs = Attrs::from_iter([
                        ("colspan", AttrValue::Int(i64::from(cell.colspan))),
                        ("rowspan", AttrValue::Int(rowspan as i64)),
                    ]);
                    self.make_node(cell.node_type, attrs, cell.content)
                })
                .collect::<Result<Vec<_>, _>>()?;
            rows.push(self.make_node(types.row, Attrs::new(), Fragment::from_children(cells))?);
        }
        Ok(rows)
    }

    /// Parse a row's `<td>`/`<th>` children into pending cells (block content,
    /// with `colspan`/`rowspan` carried through). Anything else with content
    /// goes to `outside`.
    fn parse_table_cells<'n>(
        &self,
        types: &TableTypes<'a>,
        children: &[&'n ParsedNode],
        outside: &mut Vec<&'n ParsedNode>,
    ) -> Result<Vec<PendingCell<'a>>, ReadError> {
        let mut cells = Vec::new();
        for child in children.iter().copied() {
            step();
            let ParsedNode::Element {
                tag,
                children: cell_children,
                attributes,
                ..
            } = child
            else {
                if matches!(child, ParsedNode::Text(t) if !t.trim().is_empty()) {
                    outside.push(child);
                }
                continue;
            };
            let nt = match tag.as_str() {
                "td" => types.cell,
                "th" => types.header,
                _ => {
                    if !is_dropped(tag) {
                        outside.push(child);
                    }
                    continue;
                }
            };
            let inner = self.parse_blocks(cell_children)?;
            cells.push(self.pending_cell(nt, attributes, inner)?);
        }
        Ok(cells)
    }

    /// A cell of type `nt` holding `inner`, its spans read from `attributes`.
    fn pending_cell(
        &self,
        nt: &'a NodeType,
        attributes: &[(String, String)],
        inner: Vec<Node>,
    ) -> Result<PendingCell<'a>, ReadError> {
        let inner = self.ensure_block_plus(inner)?;
        // `colspan`/`rowspan` — the only table attributes that survive
        // paste — read as Chrome 153's `td.colSpan` / `td.rowSpan` read
        // them: clamped to 1..=1000 and 0..=65534, an overflow the maximum,
        // an error or a negative value the default 1 (#1164).
        let span = |name: &str, min: u32, max: u32| {
            attr(attributes, name)
                .and_then(|v| parse_html_clamped_non_negative_integer(v, min, max))
                .unwrap_or(1)
        };
        Ok(PendingCell {
            node_type: nt,
            colspan: span("colspan", 1, 1000),
            rowspan: span("rowspan", 0, 65534),
            content: Fragment::from_children(inner),
        })
    }

    /// A `table_row` holding one empty (single-paragraph) `table_cell` — the
    /// fallback for a `<table>` with nothing in it.
    fn empty_table_row(&self, types: &TableTypes<'a>) -> Result<Node, ReadError> {
        let para = self.make_node(self.paragraph, Attrs::new(), Fragment::empty())?;
        let cell = self.make_node(
            types.cell,
            Attrs::from_iter([
                ("colspan", AttrValue::Int(1)),
                ("rowspan", AttrValue::Int(1)),
            ]),
            Fragment::from_node(para),
        )?;
        self.make_node(types.row, Attrs::new(), Fragment::from_node(cell))
    }
}
