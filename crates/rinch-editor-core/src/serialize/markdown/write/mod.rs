//! The writer: a `doc` node to Markdown.

mod escape;
pub(super) mod inline;
pub(super) mod marks;
mod out;
mod table;

use super::collect_text;
use crate::model::Node;
use crate::serialize::html::{node_to_html_bare, writes_as_div};
use escape::longest_run;
use inline::{Ctx, inline_to_md};
use out::MdOut;
use table::table_to_md;

/// Serialize a `doc` node to a markdown string. Text is escaped so that it reads
/// back as the same text; the marks Markdown has no syntax for are written as
/// the inline HTML in the module docs.
///
/// Each line is written once, at its full depth: writing costs about the size
/// of the output, however deep the lists and quotes nest.
pub fn doc_to_markdown(doc: &Node) -> String {
    let mut out = MdOut::new();
    write_blocks(&mut out, doc.content().children());
    out.finish()
}

fn write_blocks(out: &mut MdOut, blocks: &[Node]) {
    // CommonMark continues a list across blank lines when the next item has
    // the same bullet: a bullet or task list right after another is written
    // with the other bullet, so the two stay apart.
    let mut prev_bullet: Option<char> = None;
    for b in blocks {
        let bullet = if matches!(b.type_name(), "bullet_list" | "task_list") {
            Some(if prev_bullet == Some('-') { '*' } else { '-' })
        } else {
            None
        };
        let before = out.solid_writes();
        write_block(out, b, bullet.unwrap_or('-'));
        // A block that writes nothing (an empty paragraph) leaves the lists
        // around it adjacent.
        if out.solid_writes() != before {
            prev_bullet = bullet;
        }
    }
}

fn write_block(out: &mut MdOut, node: &Node, bullet: char) {
    match node.type_name() {
        "heading" => {
            let level = node.attrs().get_int("level").unwrap_or(1).clamp(1, 6) as usize;
            out.write(&"#".repeat(level));
            out.write(" ");
            out.write(&inline_to_md(node, Ctx::Heading));
            out.write("\n\n");
        }
        "code_block" => {
            let lang = node.attrs().get_str("language").unwrap_or("");
            let text = block_text(node);
            let fence = "`".repeat(longest_run(&text, '`').max(2) + 1);
            out.write(&format!("{fence}{lang}\n{text}\n{fence}\n\n"));
        }
        "blockquote" => {
            out.open_quote();
            write_blocks(out, node.content().children());
            out.close();
            out.write("\n\n");
        }
        "bullet_list" => write_list(out, node, ListKind::Bullet(bullet)),
        "task_list" => write_list(out, node, ListKind::Task(bullet)),
        "ordered_list" => write_list(
            out,
            node,
            ListKind::Ordered(node.attrs().get_int("start").unwrap_or(1)),
        ),
        "horizontal_rule" => out.write("---\n\n"),
        // An `embed` (any block atom with no tag): its HTML element as an HTML
        // block. A blank line would end the block, so a newline in an attribute
        // is written as a character reference.
        _ if writes_as_div(node.node_type()) => {
            out.write(&node_to_html_bare(node).replace('\n', "&#10;"));
            out.write("\n\n");
        }
        "table" => out.write(&table_to_md(node)),
        // paragraph and any other textblock-ish node.
        _ => {
            out.write(&inline_to_md(node, Ctx::Block));
            out.write("\n\n");
        }
    }
}

#[derive(Clone, Copy)]
enum ListKind {
    /// A bullet list, with its bullet character.
    Bullet(char),
    /// A task list (GFM's `- [ ]` / `- [x]`), with its bullet character.
    Task(char),
    /// An ordered list, with its start.
    Ordered(i64),
}

/// A list: each item's first line after its marker, its other lines indented
/// to the marker's width ([`MdOut`] drops the newlines before an item's first
/// line: `- ` before a blank line would end the item).
fn write_list(out: &mut MdOut, list: &Node, kind: ListKind) {
    for (i, item) in list.content().children().iter().enumerate() {
        let marker = match kind {
            ListKind::Ordered(start) => format!("{}. ", ordered_marker_number(start, i)),
            ListKind::Bullet(b) | ListKind::Task(b) => format!("{b} "),
        };
        let indent = marker.len();
        if let ListKind::Task(_) = kind {
            let check = if item.attrs().get_bool("checked").unwrap_or(false) {
                "[x]"
            } else {
                "[ ]"
            };
            // GFM's marker starts the item's first paragraph. Before any other
            // block it is alone on its line, the block on the next: written on
            // the marker's line, pulldown-cmark reads a quote's or a nested
            // list's continuation lines wrongly. The space after the marker is
            // what makes `- [ ]` alone on a line a marker. (`---` under the
            // marker's line is a setext heading, `[ ]` as its text, to GitHub:
            // a rule there is written `***`.)
            let first_is_para = item
                .content()
                .children()
                .iter()
                .find(|b| !writes_nothing(b))
                .is_some_and(|b| b.type_name() == "paragraph");
            let first = format!("{marker}{check} ");
            if first_is_para {
                out.open_item(first.clone(), indent);
            } else {
                out.open_task_block(first.clone(), indent);
            }
            write_blocks(out, item.content().children());
            if !out.close() {
                out.write_solid(&first);
            }
        } else {
            out.open_item(marker.clone(), indent);
            write_blocks(out, item.content().children());
            if !out.close() {
                // An empty item is its marker alone. Without it the item is
                // lost: the items after it close up, and a list that starts
                // with one is numbered from the next.
                out.write_solid(marker.trim_end());
            }
        }
        out.write("\n");
    }
    out.write("\n");
}

/// The largest number CommonMark reads as an ordered list marker: nine digits.
const MAX_LIST_NUMBER: i64 = 999_999_999;

/// The number of item `index` of an ordered list that starts at `start`.
///
/// CommonMark reads a marker of one to nine digits, so a number outside
/// `0..=999_999_999` is not a list item: written as it is, the list reads back
/// as a paragraph, or the item as text of the one before. A start outside that
/// range (a document built in code, or read from HTML's `<ol start>`) is
/// clamped into it, and an item numbered past it repeats the largest number;
/// CommonMark takes a list's start from its first item and ignores the rest.
fn ordered_marker_number(start: i64, index: usize) -> i64 {
    let index = i64::try_from(index).unwrap_or(i64::MAX);
    start
        .clamp(0, MAX_LIST_NUMBER)
        .saturating_add(index)
        .min(MAX_LIST_NUMBER)
}

/// Concatenate all descendant text (used for code blocks).
fn block_text(node: &Node) -> String {
    let mut out = String::new();
    collect_text(node, &mut out);
    out
}

/// A paragraph that writes nothing: no content, or only the spaces and tabs a
/// block's end strips. Asked of the inline writer itself, since white space
/// can write something: inside a link (`[ ](u)`), a mark tag (`<u> </u>`) or
/// code, a no-break space, or a line break (`&#10;`).
fn writes_nothing(block: &Node) -> bool {
    block.type_name() == "paragraph"
        && inline_to_md(block, Ctx::Block)
            .trim_matches([' ', '\t'])
            .is_empty()
}
