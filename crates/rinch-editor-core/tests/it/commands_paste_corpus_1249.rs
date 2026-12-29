//! The outputs of the commands that build slices (`Slice::insert_at`'s
//! callers) and of a paste over every place in a few documents, pinned by
//! hash to what main produced before #1249 changed `insert_at` and the mark
//! steps, and moved since only where a change says why (below). Split out of
//! `history_props_1249.rs`, whose documents it uses.
use crate::history_props_1249::{schema, st_html, text_positions};
use rinch_editor_core::serialize::{node_to_html, slice_from_html};
use rinch_editor_core::{Pos, Selection, Slice};

fn show(out: &mut String, name: &str, html: &str, sel: Selection, cmd: &str) {
    let mut st = st_html(html);
    st.selection = sel;
    match st.run(cmd) {
        Some(n) => {
            let u = n.run("undo").map(|u| node_to_html(&u.doc));
            out.push_str(&format!(
                "CMD {name}: {cmd} -> {} | undo -> {:?}\n",
                node_to_html(&n.doc),
                u
            ));
        }
        None => out.push_str(&format!("CMD {name}: {cmd} -> NOT APPLIED\n")),
    }
}

/// What the commands that build their content through `Slice::insert_at` (and the
/// mark steps' re-marked copies) produce, and their undo.
fn commands_out() -> String {
    let mut out = String::new();
    let o = &mut out;
    show(
        o,
        "bold->code",
        "<p><strong>a</strong>b</p>",
        Selection::cursor(Pos(2)),
        "setCodeBlock",
    );
    show(
        o,
        "br->code",
        "<p>a<br>b</p>",
        Selection::cursor(Pos(2)),
        "setCodeBlock",
    );
    show(
        o,
        "img->code",
        "<p>a<img src=\"x.png\">b</p>",
        Selection::cursor(Pos(2)),
        "setCodeBlock",
    );
    show(
        o,
        "link->code",
        "<p><a href=\"h\">a</a>b</p>",
        Selection::cursor(Pos(2)),
        "setCodeBlock",
    );
    show(
        o,
        "code->p",
        "<pre>ab</pre>",
        Selection::cursor(Pos(2)),
        "setParagraph",
    );
    show(
        o,
        "wrapquote",
        "<p>ab</p><p>cd</p>",
        Selection::text(Pos(2), Pos(6)),
        "wrapInBlockquote",
    );
    show(
        o,
        "bullet",
        "<p>ab</p><p>cd</p>",
        Selection::text(Pos(2), Pos(6)),
        "toggleBulletList",
    );
    show(
        o,
        "tasklist",
        "<p>ab</p><p>cd</p>",
        Selection::text(Pos(2), Pos(6)),
        "toggleTaskList",
    );
    show(
        o,
        "lift",
        "<ul><li><p>ab</p></li><li><p>cd</p></li></ul>",
        Selection::cursor(Pos(9)),
        "liftListItem",
    );
    show(
        o,
        "sink",
        "<ul><li><p>ab</p></li><li><p>cd</p></li></ul>",
        Selection::cursor(Pos(9)),
        "sinkListItem",
    );
    show(
        o,
        "heading->code multi",
        "<h2>a<strong>b</strong></h2><p>c<br>d</p>",
        Selection::text(Pos(2), Pos(8)),
        "setCodeBlock",
    );
    for (from, to) in [(2, 3), (1, 2)] {
        let st = st_html("<p>a<strong>b</strong>c</p>");
        let mut s = st.clone();
        s.selection = Selection::text(Pos(from), Pos(to));
        let n = s.run("toggleBold").unwrap();
        let u = n.run("undo").unwrap();
        out.push_str(&format!(
            "BOLD {from}..{to}: {} children {} | undo {} children {} eq {}\n",
            node_to_html(&n.doc),
            n.doc.child(0).child_count(),
            node_to_html(&u.doc),
            u.doc.child(0).child_count(),
            u.doc == st.doc
        ));
    }
    out
}

/// A paste of each snippet, with each open depth, over ranges at every place.
fn paste_out() -> String {
    let docs = [
        "<p>ab<strong>cd</strong>ef</p><pre>xyz</pre>",
        "<ul><li><p>a<em>b</em>c</p></li></ul><blockquote><p>q<br>r</p></blockquote>",
        "<h2>he<strong>ad</strong></h2><p>t<img src=\"i.png\">u</p>",
        "<table><tr><td><p>a<strong>b</strong></p></td><td><p>c</p></td></tr></table><p>z</p>",
    ];
    let snippets = [
        "<p>x</p><pre>y</pre>",
        "<pre>c1</pre><p>p2</p>",
        "<p>a</p><h1>h</h1>",
        "<ul><li><p>l1</p></li><li><p>l2</p></li></ul>",
        "<blockquote><p>q</p></blockquote><pre>k</pre>",
        "<p><strong>b</strong></p><pre>z<br>w</pre>",
        "<pre>only</pre>",
        "<p>1</p><p>2</p><p>3</p>",
    ];
    let mut out = String::new();
    let schema = schema();
    for d in docs {
        for sn in snippets {
            let st0 = st_html(d);
            let slice = slice_from_html(&schema, sn).unwrap();
            for open in [(0, 0), (1, 1), (1, 0), (0, 1)] {
                let sl = Slice::new(slice.content.clone(), open.0, open.1);
                let tp = text_positions(&st0.doc);
                for (i, &a) in tp.iter().enumerate() {
                    for &b in tp.iter().skip(i).step_by(3).take(4) {
                        let mut tr = st0.tr();
                        tr.set_selection(Selection::text(Pos(a), Pos(b)));
                        let r = match tr.replace_selection(sl.clone()) {
                            Ok(_) => node_to_html(tr.doc()),
                            Err(e) => format!("ERR {e}"),
                        };
                        out.push_str(&format!("{d} | {sn} | {open:?} | {a}-{b} => {r}\n"));
                    }
                }
            }
        }
    }
    out
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// The commands and pastes produce, byte for byte, what they produced on main
/// before #1249 changed `Slice::insert_at` (PM's `canReplace` check) and the mark
/// steps (joined text). The hashes are of main's outputs (fb5ebc36), measured with
/// this file; the paste output is 2538 lines.
#[test]
fn commands_and_paste_match_main() {
    assert_eq!(fnv(&commands_out()), COMMANDS_HASH, "{}", commands_out());
    assert_eq!(fnv(&paste_out()), PASTE_HASH);
}

const COMMANDS_HASH: u64 = 9266202348521479181;
/// Since #1930, a paste over a range whose ends are in different isolating
/// nodes is fitted: 148 lines of the table document went from `ERR` (the plain
/// replace's refusal) to a fitted result; no other line changed.
/// Since #3096, the writer writes a textblock that ends in a hard break with
/// the placeholder `<br>` after it (`<p>q<br><br></p>`): 20 lines changed, and
/// with each `<br><br></tag>` written back as `<br></tag>` the output hashes to
/// the previous value, 2303484980220912611, so no document changed.
/// Since #3102, a closed block pasted at the start of a heading or a code
/// block goes before it: 82 lines changed. 80 lose the empty `<h2></h2>` or
/// `<pre></pre>` the fit left before the paste; where the range ends inside
/// that heading or code block, the text after it stays in a block of its type
/// (a plain paragraph the slice ends in joins it and takes its type; another
/// heading or a code block stays apart from it). The other 2 pasted `<p><strong>b</strong></p>` at
/// the start of `<pre>xyz</pre>`: the bold paragraph used to go into the
/// code block's start, its mark stripped, and now goes before it.
/// Since #3639/#3100, the text after a range that ends in a heading or code
/// block stays in a block of its type wherever the range starts: 104 of the
/// 2556 lines changed, each in the heading or code block's own text. The
/// paste's last plain paragraph joins it as that type (`<p>3yz</p>` is
/// `<pre>3yz</pre>`, from the middle of `<h2>` `<p>3ead</p>` is
/// `<h2>3ead</h2>`), a pasted heading the text used to join leaves it a
/// block of its own (`<h1>hz</h1>` is `<h1>h</h1><pre>z</pre>`), and at the
/// block's start the slice's first paragraph no longer continues it (`<h2>1</h2>`
/// then `<p>3head</p>` is `<p>1</p>` then `<h2>3head</h2>`).
/// Since #3651, 43 of the 2272 pastes changed. 12 put paragraphs into the
/// middle of `<pre>xyz</pre>` open at both ends: they are lines of the code
/// block's text (`<pre>xx\nyyz</pre>`) where the code block was split around
/// them. The other 31 replace the range from the start of `<h2>head</h2>`
/// into `<p>t<img>u</p>`: it is deleted first, the text kept stays a
/// heading (`<h2><img>u</h2>`), and the slice is pasted at its start, so a
/// first paragraph no longer becomes the heading (`<h2>x</h2>` is
/// `<p>x</p>`) and a last one joins it (`<p>3<img>u</p>` is `<h2>3<img>u</h2>`).
/// Since #3679 and #3680, 18 of the 2272 pastes changed. 2 paste a heading in
/// the middle of `<pre>xyz</pre>`, which is now a line of its own (`h\nyz`,
/// was `hyz`). 16 replace a range from the list item into the quote after
/// the list: the text after the range stays in the quote, where the paste's
/// last paragraph joins it (`<blockquote><p>3r</p></blockquote>`, was
/// `<p>3r</p>` in the item and the quote gone), and a last heading or code
/// block stays before it (`<pre>y</pre>`, then `<blockquote><p>r</p></blockquote>`).
/// Since #3705, 21 of the 2272 pastes changed, each over a range out of a
/// container its end is not in, now as Chrome 159 pastes it. 9 run from
/// the list item into the quote after the list: nothing pasted leaves the
/// item, and the quote keeps the text after the range
/// (`<li><p>a1</p><p>2</p><p>3</p></li>`, then `<blockquote><p>r</p></blockquote>`;
/// was `<p>3r</p>` in the quote). 12 run out of the table's first cell into
/// `<p>z</p>`: its second cell is emptied, where the fit took it out of the
/// row, and from the cell's text's end `z` stays a paragraph after the
/// table (`<td><p>ab1</p><p>2</p><p>3</p></td><td><p></p></td>`, then
/// `<p>z</p>`; was `<p>3z</p>` in the cell). 12 more paste a slice
/// closed at its end (open `(1, 0)`) out of the first cell (or the second,
/// to the end of `<p>z</p>`): its row keeps the second cell, emptied
/// (`<td><p>x</p><pre>y</pre></td><td><p></p></td>`; was the cell gone).
/// Since #3725, 40 of the 2272 pastes (2288 lines) changed, all out of the table's first
/// cell into `<p>z</p>`, each of a slice closed at its start or of one that
/// starts in a list or quote: the row keeps its second cell, emptied
/// (`<td><p>x</p><pre>y</pre></td><td><p></p></td>`; was the cell gone), and
/// from the cell's text's end `z` stays a paragraph after the table (was
/// `<pre>yz</pre>` in the cell).
const PASTE_HASH: u64 = 11613170096838092196;
