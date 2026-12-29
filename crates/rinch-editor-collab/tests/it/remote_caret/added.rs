//! What a peer puts between the ends of my selection was not selected, and what I type next
//! must not delete it, whatever kind of content it is.

use super::*;
use rinch_editor_core::serialize::node_to_html;
use rinch_editor_core::{AttrValue, SetNodeAttrStep, Slice};

const EMBED: &str = r#"<div data-pm-type="embed" data-id="7"></div>"#;
const OTHER_EMBED: &str = r#"<div data-pm-type="embed" data-id="8"></div>"#;
const CELL: &str = "<table><tbody><tr><td><p></p></td></tr></tbody></table>";
const TWO_CELLS: &str = "<table><tbody><tr><td><p></p></td><td><p></p></td></tr></tbody></table>";
const WIDE_CELL: &str = r#"<table><tbody><tr><td colspan="2"><p></p></td></tr></tbody></table>"#;
const HEADER_CELL: &str = "<table><tbody><tr><th><p></p></th></tr></tbody></table>";
const PICTURE: &str = r#"<p>a<img src="a.png"></p>"#;

/// The document of every case: my selection goes from "on" to "tw", around `between`.
fn around(between: &str) -> String {
    format!("<p>one</p>{between}<p>two</p><p>last</p>")
}

fn html(doc: &Node) -> String {
    (0..doc.child_count())
        .map(|i| node_to_html(doc.child(i)))
        .collect()
}

/// Where the first node of type `name` is.
fn place_of(doc: &Node, name: &str) -> usize {
    let mut found = None;
    doc.nodes_between(0, doc.content_size(), &mut |node, at, _| {
        if node.type_name() == name {
            found = found.or(Some(at));
        }
        true
    });
    found.unwrap_or_else(|| panic!("no {name}"))
}

impl Peer {
    /// An edit as an editor records it: an atom it writes is a new one, however equal.
    fn write(&mut self, f: impl FnOnce(&mut Transaction)) {
        let mut tr = self.state.tr();
        f(&mut tr);
        let next = self.state.apply(tr);
        self.session
            .record_local_keeping(&self.schema, &self.state.doc, &next.doc, &[])
            .expect("the edit projects");
        self.state = next;
    }

    /// Write `what` where the blocks between "one" and "two" are.
    fn put_between(&mut self, what: &str) {
        let content = slice_from_html(&self.schema, &around(what)).unwrap();
        let content = content.content.clone();
        let blocks = (1..content.child_count() - 2).map(|i| content.child(i).clone());
        let blocks = Fragment::from_children(blocks.collect());
        let (from, to) = (self.after("one") + 1, self.after("two") - 4);
        self.write(|tr| {
            tr.replace(from, to, Slice::new(blocks, 0, 0)).unwrap();
        });
    }

    /// Cut the node of type `name` and put it back at `to` of the document without it.
    fn move_node(&mut self, name: &str, to: impl FnOnce(&Peer) -> usize) {
        let at = place_of(&self.state.doc, name);
        let node = self.state.doc.node_at(at).unwrap();
        let size = node.node_size();
        self.write(|tr| {
            tr.replace(at, at + size, Slice::empty()).unwrap();
        });
        let to = to(self);
        self.write(|tr| {
            let node = Slice::new(Fragment::from_node(node), 0, 0);
            tr.replace(to, to, node).unwrap();
        });
    }
}

/// What the peer does.
enum Edit {
    /// Writes this in place of what is between.
    Put(&'static str),
    Do(fn(&mut Peer)),
}
use Edit::{Do, Put};

/// How the selection is to come out.
#[derive(Clone, Copy, PartialEq)]
enum Is {
    Caret,
    Kept,
}
use Is::{Caret, Kept};

const LONG: &str = "The committee met on Tuesday to discuss the plans for the new harbour wall, and \
    agreed that the work should begin in the spring, once the storms are over and the money \
    has been raised by the town.";

/// Type `text` over everything between "one" and "two".
fn type_over(them: &mut Peer, text: &str) {
    let (from, to) = (them.after("one") + 2, them.after("two") - 5);
    them.select(from, to);
    them.type_text(text);
}

fn run(them: &mut Peer, command: &str) {
    let next = them.state.run(command).unwrap();
    them.commit(next);
}

#[test]
fn nothing_a_peer_puts_into_a_selection_is_typed_over() {
    let two_long = format!("<p>{LONG}</p><p>{LONG}</p>");
    let cases: &[(&str, &str, Edit, Is)] = &[
        // Something where nothing was.
        ("empty paragraph", "", Put("<p></p>"), Caret),
        ("empty heading", "", Put("<h2></h2>"), Caret),
        ("empty code", "", Put("<pre><code></code></pre>"), Caret),
        (
            "empty quote",
            "",
            Put("<blockquote><p></p></blockquote>"),
            Caret,
        ),
        ("empty bullets", "", Put("<ul><li><p></p></li></ul>"), Caret),
        ("empty numbers", "", Put("<ol><li><p></p></li></ol>"), Caret),
        ("empty table", "", Put(CELL), Caret),
        ("rule", "", Put("<hr>"), Caret),
        ("embed", "", Put(EMBED), Caret),
        ("picture", "", Put(r#"<p><img src="a.png"></p>"#), Caret),
        ("hard break", "<p>a b</p>", Put("<p>a<br>b</p>"), Caret),
        (
            "insertTable in an empty line",
            "<p></p>",
            Do(|them| {
                let at = them.after("one") + 2;
                them.select(at, at);
                let next = them.state.run("insertTable").unwrap();
                them.commit(next);
            }),
            Caret,
        ),
        // Something in place of another thing, as many as before.
        ("rule to embed", "<hr>", Put(EMBED), Caret),
        ("rule to table", "<hr>", Put(CELL), Caret),
        ("rule to empty line", "<hr>", Put("<p></p>"), Caret),
        ("rule to another rule", "<hr>", Put("<hr>"), Caret),
        ("empty line to rule", "<p></p>", Put("<hr>"), Caret),
        ("embed to other embed", EMBED, Put(OTHER_EMBED), Caret),
        ("embed to an equal one", EMBED, Put(EMBED), Caret),
        ("table to embed", CELL, Put(EMBED), Caret),
        (
            "list to table",
            "<ul><li><p></p></li></ul>",
            Put(CELL),
            Caret,
        ),
        (
            "bullets to numbers",
            "<ul><li><p>a</p></li></ul>",
            Put("<ol><li><p>a</p></li></ol>"),
            Caret,
        ),
        (
            "picture to other",
            PICTURE,
            Put(r#"<p>a<img src="b.png"></p>"#),
            Caret,
        ),
        ("picture to an equal one", PICTURE, Put(PICTURE), Caret),
        ("picture to break", PICTURE, Put("<p><br>a</p>"), Caret),
        // More of what was there.
        ("cell", CELL, Put(TWO_CELLS), Caret),
        (
            "list item",
            "<ul><li><p>a</p></li></ul>",
            Put("<ul><li><p>a</p></li><li><p></p></li></ul>"),
            Caret,
        ),
        (
            "rule in a quote",
            "<blockquote><p>a</p></blockquote>",
            Put("<blockquote><p>a</p><hr></blockquote>"),
            Caret,
        ),
        // The same letters as something else.
        ("wider cell", CELL, Put(WIDE_CELL), Caret),
        ("header cell", CELL, Put(HEADER_CELL), Caret),
        (
            "quoted",
            "<p>a</p>",
            Put("<blockquote><p>a</p></blockquote>"),
            Caret,
        ),
        ("heading", "<p>a</p>", Put("<h2>a</h2>"), Caret),
        ("heading level", "<h2>a</h2>", Put("<h3>a</h3>"), Caret),
        ("empty heading level", "<h2></h2>", Put("<h3></h3>"), Caret),
        ("code", "<p>a</p>", Put("<pre><code>a</code></pre>"), Caret),
        ("bold", "<p>a</p>", Put("<p><b>a</b></p>"), Caret),
        (
            "link target",
            r#"<p><a href="https://a.example">a</a></p>"#,
            Put(r#"<p><a href="https://b.example">a</a></p>"#),
            Caret,
        ),
        (
            "attribute of the same embed",
            EMBED,
            Do(|them| {
                let pos = place_of(&them.state.doc, "embed");
                them.edit(|tr| {
                    let step = SetNodeAttrStep::new(pos, "data-id", AttrValue::from("9"));
                    tr.step(Box::new(step)).unwrap();
                });
            }),
            Caret,
        ),
        // Moved, into the selection or within it.
        (
            "embed moved in",
            "",
            Do(|them| {
                them.put_caret_after("last");
                let end = them.state.doc.content_size();
                let node = slice_from_html(&them.schema, &around(EMBED)).unwrap();
                let node = Fragment::from_node(node.content.child(1).clone());
                them.write(|tr| {
                    tr.replace(end, end, Slice::new(node, 0, 0)).unwrap();
                });
                them.move_node("embed", |them| them.after("one") + 1);
            }),
            Caret,
        ),
        (
            "rule moved within",
            "<hr><p>a</p>",
            Do(|them| them.move_node("horizontal_rule", |them| them.after("a") + 1)),
            Caret,
        ),
        (
            "picture moved within",
            r#"<p><img src="a.png">a</p><p>b</p>"#,
            Do(|them| them.move_node("image", |them| them.after("b"))),
            Caret,
        ),
        // Nothing put in.
        ("typed elsewhere", "<p>a</p>", Do(|_| {}), Kept),
        (
            "typed elsewhere, round all kinds",
            r#"<hr><div data-pm-type="embed" data-id="7"></div><p>a<img src="a.png"><b>b</b><br>c</p><p></p><table><tbody><tr><td><p></p></td></tr></tbody></table><ul><li><p>d</p></li></ul>"#,
            Do(|_| {}),
            Kept,
        ),
        (
            "all kinds put in outside",
            r#"<div data-pm-type="embed" data-id="7"></div><p>a<img src="a.png"></p>"#,
            Do(|them| {
                let node = slice_from_html(&them.schema, &around(&format!("<hr>{EMBED}{CELL}")));
                let content = node.unwrap().content.clone();
                let nodes = (1..4).map(|i| content.child(i).clone()).collect();
                let nodes = Slice::new(Fragment::from_children(nodes), 0, 0);
                let end = them.state.doc.content_size();
                them.write(|tr| {
                    tr.replace(end, end, nodes.clone()).unwrap();
                });
                // An edit of its own: one from start to end would write "one" anew.
                them.write(|tr| {
                    tr.replace(0, 0, nodes).unwrap();
                });
            }),
            Kept,
        ),
        (
            "embed deleted",
            r#"<div data-pm-type="embed" data-id="7"></div><hr><p>a<img src="a.png"></p>"#,
            Do(|them| {
                let at = place_of(&them.state.doc, "embed");
                them.write(|tr| {
                    tr.replace(at, at + 1, Slice::empty()).unwrap();
                });
            }),
            Caret,
        ),
        (
            "split before a picture",
            r#"<h2>a b<b>c</b><img src="a.png">d</h2>"#,
            Do(|them| {
                them.put_caret_after("a ");
                them.enter();
            }),
            Caret,
        ),
        // Words, also ones made of letters that were there.
        (
            "a word",
            "<p>a</p>",
            Do(|them| them.type_after("a", "b")),
            Caret,
        ),
        ("in an empty line", "<p></p>", Put("<p>a</p>"), Caret),
        (
            "a few letters over a paragraph",
            &two_long[..two_long.len() / 2],
            Do(|them| type_over(them, "The wall is done.")),
            Caret,
        ),
        (
            "one letter over two paragraphs",
            &two_long,
            Do(|them| type_over(them, "T")),
            Caret,
        ),
        (
            "a sentence over two paragraphs",
            &two_long,
            Do(|them| type_over(them, "The work begins in spring.")),
            Caret,
        ),
        (
            "the same word again",
            "<p>a b</p>",
            Do(|them| {
                let at = them.after("a b");
                them.cut(at - 1, at);
                them.type_text("b");
            }),
            Caret,
        ),
        (
            "a deletion undone",
            "<p>a b</p>",
            Do(|them| {
                let at = them.after("a b");
                them.cut(at - 1, at);
                run(them, "undo");
            }),
            Caret,
        ),
        (
            "heading that the selection ends in",
            "",
            Do(|them| {
                them.put_caret_after("two");
                run(them, "setHeading1");
            }),
            Caret,
        ),
        (
            "heading that the selection starts in",
            "",
            Do(|them| {
                them.put_caret_after("one");
                run(them, "setHeading1");
            }),
            Kept,
        ),
        (
            "letters deleted",
            "<p>a b c</p>",
            Do(|them| {
                let at = them.after("a b");
                them.cut(at - 1, at);
            }),
            Caret,
        ),
        (
            "list deleted",
            "<ul><li><p>a</p></li></ul>",
            Do(|them| {
                let (from, to) = (them.after("one") + 1, them.after("two") - 4);
                them.cut(from, to);
            }),
            Caret,
        ),
        (
            "bold up to both ends",
            "<p>a</p>",
            Do(|them| {
                for (from, to) in [("", "on"), ("tw", "two")] {
                    let (from, to) = (them.after(from).max(1), them.after(to));
                    them.select(from, to);
                    run(them, "toggleBold");
                }
            }),
            Kept,
        ),
    ];
    let mut bad = Vec::new();
    for (what, between, edit, is) in cases {
        for (beside, backwards) in [(true, false), (true, true), (false, false)] {
            let (mut me, mut them) = from_html(&around(between));
            let (from, to) = (me.after("on"), me.after("tw"));
            let ends = if backwards { (to, from) } else { (from, to) };
            me.select(ends.0, ends.1);
            match edit {
                Put(html) => them.put_between(html),
                Do(edit) => edit(&mut them),
            }
            if beside {
                them.type_after("last", "!");
            }
            me.takes_all_of(&mut them);
            assert_eq!(me.state.doc, them.state.doc, "{what}");
            let (kept, before) = (!me.state.selection.is_empty(), html(&me.state.doc));
            me.type_text("X");
            let after = html(&me.state.doc);
            let right = match is {
                Kept => kept && me.texts().iter().any(|text| text == "onXo"),
                Caret => !kept && after.replacen('X', "", 1) == before,
            };
            if !right {
                bad.push(format!(
                    "{what}, beside {beside}, backwards {backwards}: {after}"
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{} bad:\n{}", bad.len(), bad.join("\n"));
}

/// A picture I put in since the last update is not known by its id yet: a peer's typing
/// elsewhere is still no reason to lose the selection over it, a picture of its own is.
#[test]
fn a_selection_over_a_picture_just_put_in_is_kept() {
    for swapped in [false, true] {
        let (mut me, mut them) = from_html(&around("<p>a</p>"));
        let picture = slice_from_html(&me.schema, &around(PICTURE)).unwrap();
        let picture = picture.content.child(1).child(1).clone();
        let at = me.after("a");
        me.write(|tr| {
            tr.replace(at, at, Slice::new(Fragment::from_node(picture), 0, 0))
                .unwrap();
        });
        them.takes_all_of(&mut me);
        me.select(me.after("on"), me.after("tw"));
        if swapped {
            them.put_between(PICTURE);
        }
        // At both ends of the document, so that the picture is among what changed.
        them.select(1, 1);
        them.type_text("b");
        them.type_after("last", "!");
        me.takes_all_of(&mut them);
        assert_eq!(
            !me.state.selection.is_empty(),
            !swapped,
            "swapped {swapped}"
        );
    }
}

/// A selection inside a paragraph, a list, a quote or a table cell, alone or with the block
/// below: what a peer does beside it leaves it, what it does in it makes it a caret.
#[test]
fn only_what_a_peer_does_inside_a_selection_ends_it() {
    let bold = |them: &mut Peer, from: &str, to: &str| {
        them.select(them.after(from), them.after(to));
        run(them, "toggleBold");
    };
    type Edit<'a> = (&'a str, &'a dyn Fn(&mut Peer), Is);
    let edits: [Edit; 10] = [
        ("typed before", &|p| p.type_after("sa", "ZZ"), Kept),
        ("typed right before", &|p| p.type_after("salt ", "ZZ"), Kept),
        ("typed after", &|p| p.type_after("rope", "ZZ"), Kept),
        (
            "typed in another block",
            &|p| p.type_after("last", "Z"),
            Kept,
        ),
        ("bold before", &|p| bold(p, "s", "sal"), Kept),
        ("bold after", &|p| bold(p, "ro", "rope"), Kept),
        (
            "deleted inside",
            &|p| p.cut(p.after("salt a"), p.after("salt an")),
            Caret,
        ),
        ("typed inside", &|p| p.type_after("salt a", "ZZ"), Caret),
        ("bold inside", &|p| bold(p, "salt a", "salt an"), Caret),
        (
            "split inside",
            &|p| {
                p.put_caret_after("salt a");
                p.enter();
            },
            Caret,
        ),
    ];
    let lines = "<p>salt and tar</p><p>rope</p>";
    for around in [
        "L",
        "<ul><li>L</li><li><p>wax</p></li></ul>",
        "<blockquote>L</blockquote>",
        "<table><tbody><tr><td><p>nail</p></td><td>L</td></tr></tbody></table>",
    ] {
        let html = format!("<p>top</p>{}<p>last</p>", around.replace('L', lines));
        for (from, to) in [("salt ", "salt and"), ("salt ", "ro")] {
            for (what, edit, is) in &edits {
                let (mut me, mut them) = from_html(&html);
                me.select(me.after(from), me.after(to));
                edit(&mut them);
                me.takes_all_of(&mut them);
                let selection = &me.state.selection;
                let what = format!("{what}, {from:?} to {to:?} in {around}: {selection:?}");
                assert_eq!(!selection.is_empty(), *is == Kept, "{what}");
                if *is == Kept {
                    // Text a peer put at an edge stays out.
                    let from = me.after("lt ") + if what.contains("right") { 2 } else { 0 };
                    let from = if what.contains("typed before") {
                        me.after("ZZlt ")
                    } else {
                        from
                    };
                    let to = me.after(to.trim_start_matches("salt "));
                    assert_eq!((selection.from().0, selection.to().0), (from, to), "{what}");
                }
            }
        }
    }
}

/// A peer deletes a paragraph and puts an equal one after another equal one: mine is gone,
/// and the selection does not go on to one it was not in.
#[test]
fn a_selection_never_goes_to_an_equal_paragraph() {
    for deleted in 0..3 {
        let (mut me, mut them) = paragraphs(&["same", "same", "same", "last"]);
        let mine = |at: usize| (6 * at + 2, 6 * at + 4);
        me.select(mine(1).0, mine(1).1);
        them.cut(6 * deleted, 6 * deleted + 6);
        them.edit(|tr| {
            let same = tr.doc().child(0).clone();
            let same = Slice::new(Fragment::from_node(same), 0, 0);
            tr.replace(12, 12, same).unwrap();
        });
        me.takes_all_of(&mut them);
        assert_eq!(me.texts(), ["same", "same", "same", "last"]);
        let now = (me.state.selection.from().0, me.state.selection.to().0);
        match deleted {
            0 => assert_eq!(now, mine(0)),
            1 => assert_eq!(now.0, now.1),
            _ => assert_eq!(now, mine(1)),
        }
    }
}

/// Cells selected as cells are deleted with what is in them.
#[test]
fn selected_cells_are_not_kept_over_an_embed_a_peer_changed() {
    let html = format!("<p>one</p><table><tbody><tr><td>{EMBED}<p>a</p></td></tr></tbody></table>");
    let (mut me, mut them) = from_html(&html);
    let cell = place_of(&me.state.doc, "table_cell");
    me.edit(|tr| {
        tr.set_selection(Selection::cell(Pos(cell), Pos(cell)));
    });
    let pos = place_of(&them.state.doc, "embed");
    them.edit(|tr| {
        let step = SetNodeAttrStep::new(pos, "data-id", AttrValue::from("9"));
        tr.step(Box::new(step)).unwrap();
    });
    me.takes_all_of(&mut them);
    assert_eq!(
        me.state.selection,
        Selection::cursor(Pos(me.after("a") - 1))
    );
}

/// What is left of a node selection next to a new embed is a caret, not that embed.
#[test]
fn a_selected_embed_that_is_deleted_does_not_select_a_new_one() {
    use rinch_editor_core::NodeSelection;
    let (mut me, mut them) = from_html(&around(EMBED));
    let at = place_of(&me.state.doc, "embed");
    me.edit(|tr| {
        tr.set_selection(Selection::Node(NodeSelection {
            anchor: Pos(at),
            head: Pos(at + 1),
        }));
    });
    them.put_between(OTHER_EMBED);
    me.takes_all_of(&mut them);
    assert!(matches!(me.state.selection, Selection::Text(_)));
    assert!(me.state.selection.is_empty());
}
