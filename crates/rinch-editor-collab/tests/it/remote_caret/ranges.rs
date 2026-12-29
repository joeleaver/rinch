//! Both ends of a selection are decided together: it never turns round, never takes in what
//! was not selected, and can always be typed over.

use super::*;
use rinch_editor_core::serialize::node_to_html;

/// Every block of the document, a rule as a dash.
fn outline(doc: &Node) -> Vec<String> {
    (0..doc.child_count())
        .map(|i| match doc.child(i) {
            rule if rule.is_leaf() => "-".to_string(),
            block => node_to_html(block),
        })
        .collect()
}

/// A peer deletes the paragraph "gone", which one end of my selection is in or both, and
/// types after "last": a range that cannot be kept is a caret, and an X typed then takes
/// nothing away.
#[test]
fn a_selection_into_a_deleted_paragraph_is_a_caret_and_takes_nothing() {
    const TABLE: &str = "<table><tbody><tr><td><p>cell</p></td></tr></tbody></table>";
    for (html, from, to) in [
        ("<p>one two</p><p>gone</p><hr><p>last</p>", "one", "go"),
        ("<p>one</p><hr><p>gone</p><p>two</p><p>last</p>", "go", "tw"),
        ("<p>one two</p><hr><p>gone</p><hr><p>last</p>", "one", "go"),
        (
            "<p>one</p><hr><p>gone</p><hr><p>two</p><p>last</p>",
            "go",
            "tw",
        ),
        ("<hr><p>gone</p><hr><p>last</p>", "g", "go"),
        ("<p>one</p><hr><p>gone</p><hr><p>last</p>", "g", "go"),
        (
            "<p>one</p><hr><hr><p>gone</p><hr><hr><p>last</p>",
            "g",
            "gon",
        ),
        ("<p>one</p><p>gone</p><p>last</p>", "g", "go"),
        ("<p>one</p><p>gone</p>T<p>last</p>", "on", "go"),
        ("<p>one</p>T<p>gone</p>T<p>last</p>", "g", "go"),
        ("<p>one</p>T<p>gone</p><p>two</p><p>last</p>", "go", "tw"),
    ] {
        let html = html.replace('T', TABLE);
        for backwards in [false, true] {
            for typed in ["!", ""] {
                let (mut me, mut them) = from_html(&html);
                let (from, to) = (me.after(from), me.after(to));
                let (anchor, head) = if backwards { (to, from) } else { (from, to) };
                me.select(anchor, head);
                let end = them.after("gone");
                them.cut(end - 5, end + 1);
                if !typed.is_empty() {
                    them.type_after("last", typed);
                }
                me.takes_all_of(&mut them);
                let what = format!("{html} backwards {backwards}: {:?}", me.state.selection);
                assert!(me.state.selection.is_empty(), "{what}");
                let before = outline(&me.state.doc);
                let mut tr = me.state.tr();
                tr.insert_text("X").expect(&what);
                let after = outline(&me.state.apply(tr).doc);
                let without: Vec<String> = after.iter().map(|b| b.replacen('X', "", 1)).collect();
                assert_eq!(without, before, "{what}");
            }
        }
    }
}

/// What a peer types right before a selection stays out of it, and what it types right
/// after too.
#[test]
fn text_typed_at_the_edges_of_a_selection_stays_out() {
    for elsewhere in [false, true] {
        let (mut me, mut them) = paragraphs(&["one two three", "last"]);
        let (from, to) = (me.after("one "), me.after("two"));
        me.select(from, to);
        them.type_after("one ", "and ");
        them.type_after("two", " or");
        if elsewhere {
            them.type_after("last", "!");
            them.enter();
        }
        me.takes_all_of(&mut them);
        me.type_text("X");
        assert_eq!(me.texts()[0], "one and X or three");
    }
}

/// A block a peer moves, or a paragraph it adds, between the ends was not selected, and
/// typing over the selection would delete it: a caret. A split in there adds nothing.
#[test]
fn a_block_put_between_the_ends_of_a_selection_makes_it_a_caret() {
    for (added, kept) in [("moved", false), ("new", false), ("split", true)] {
        let (mut me, mut them) = paragraphs(&["one", "two three", "four", "moved", "last"]);
        me.select(me.after("on"), me.after("fo"));
        if added == "split" {
            them.put_caret_after("two");
            them.enter();
        } else {
            if added == "moved" {
                let end = them.after("moved");
                them.cut(end - 6, end + 1);
            }
            them.put_caret_after("one");
            them.enter();
            them.type_text(added);
        }
        me.takes_all_of(&mut them);
        assert_eq!(
            !me.state.selection.is_empty(),
            kept,
            "{added}: {:?}",
            me.texts()
        );
        me.type_text("X");
        let texts = me.texts();
        assert_eq!(texts.iter().any(|t| t == added), !kept, "{texts:?}");
    }
}

/// An end in an empty paragraph, and one at the end of its text: what a peer types there
/// stays out of the selection.
#[test]
fn text_typed_where_a_selection_starts_stays_out() {
    for first in ["", "one"] {
        let (mut me, mut them) = paragraphs(&[first, "two", "last"]);
        me.select(1 + first.len(), me.after("two"));
        them.select(1 + first.len(), 1 + first.len());
        them.type_text(" more");
        them.type_after("last", "!");
        me.takes_all_of(&mut them);
        me.type_text("X");
        assert_eq!(me.texts(), [format!("{first} moreX"), "last!".into()]);
    }
}
