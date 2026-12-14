//! Tables: GFM pipe tables, or HTML `<table>` blocks.

use super::inline::{Ctx, inline_to_md};
use crate::model::Node;
use crate::serialize::html::node_to_html_bare;

/// A GFM pipe table when the table is one (a header row and only that, no
/// merged cells, one inline paragraph per cell, one alignment per column);
/// otherwise an HTML `<table>` block.
pub(super) fn table_to_md(table: &Node) -> String {
    match pipe_table(table) {
        Some(md) => md,
        None => html_table(table),
    }
}

pub(super) fn pipe_table(table: &Node) -> Option<String> {
    let rows = table.content().children();
    let width = rows.first()?.child_count();
    if width == 0 {
        return None;
    }
    // Each column's alignment, `Some(None)` for unset: a column whose cells
    // disagree (an explicit left beside an unset one, #2210) has no delimiter
    // that says so, and falls back to HTML.
    let mut aligns: Vec<Option<Option<&str>>> = vec![None; width];
    let mut lines: Vec<String> = Vec::with_capacity(rows.len() + 1);
    for (r, row) in rows.iter().enumerate() {
        if row.child_count() != width {
            return None;
        }
        let mut cells = Vec::with_capacity(width);
        for (c, cell) in row.content().children().iter().enumerate() {
            let want = if r == 0 {
                "table_header_cell"
            } else {
                "table_cell"
            };
            if cell.type_name() != want
                || cell.attrs().get_int("colspan").unwrap_or(1) != 1
                || cell.attrs().get_int("rowspan").unwrap_or(1) != 1
                || cell.child_count() != 1
            {
                return None;
            }
            let para = cell.child(0);
            if para.type_name() != "paragraph"
                || para
                    .content()
                    .children()
                    .iter()
                    .any(|n| n.type_name() == "hard_break")
            {
                return None;
            }
            let align = match para.attrs().get_str("text_align") {
                None => None,
                Some(a @ ("left" | "center" | "right")) => Some(a),
                Some(_) => return None,
            };
            match aligns[c] {
                None => aligns[c] = Some(align),
                Some(a) if a == align => {}
                Some(_) => return None,
            }
            cells.push(inline_to_md(para, Ctx::Cell));
        }
        lines.push(pipe_row(&cells));
        if r == 0 {
            let delims: Vec<String> = aligns
                .iter()
                .map(|a| match a.flatten() {
                    Some("left") => ":---".to_string(),
                    Some("center") => ":---:".to_string(),
                    Some("right") => "---:".to_string(),
                    _ => "---".to_string(),
                })
                .collect();
            lines.push(pipe_row(&delims));
        }
    }
    Some(format!("{}\n\n", lines.join("\n")))
}

pub(super) fn pipe_row(cells: &[String]) -> String {
    let mut s = String::from("|");
    for c in cells {
        s.push(' ');
        s.push_str(c);
        s.push_str(" |");
    }
    s
}

/// An HTML table block. A blank line would end the block, so newlines in cell
/// text (a code block) are written as `&#10;`; each row gets a line of its own.
pub(super) fn html_table(table: &Node) -> String {
    let html = node_to_html_bare(table)
        .replace('\n', "&#10;")
        .replace("</tr>", "</tr>\n");
    let html = match html.strip_prefix("<table>") {
        Some(rest) => format!("<table>\n{rest}"),
        None => html,
    };
    format!("{html}\n\n")
}
