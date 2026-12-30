//! `Decoration::node_with_attrs` (#3099): how a decoration's attributes merge
//! with the element's own and with each other, that the element's own come
//! back, through the view's own writes and new hosts, and that nothing of a
//! decoration leaves the view. The random walk is in `node_decorations.rs`.

use rinch_core::dom::NodeId;
use rinch_editor_core::serialize::node_to_html;
use rinch_editor_core::{Pos, Selection};

use super::node_decorations::{Ask, List, Page, page, view};

fn attr(p: &Page, id: NodeId, name: &str) -> Option<String> {
    p.handle_for(id).get_attribute(name)
}

/// A paragraph with an own `data-x`, an indent and an alignment.
fn marked() -> Page {
    let p = page("<p>one</p><p>two</p>");
    p.handle.set_selection(Selection::cursor(Pos(2)));
    assert!(p.handle.set_block_data_attr("data-x", Some("own")));
    assert!(p.handle.command("setTextAlignRight"));
    p
}

#[test]
fn attributes_merge_over_the_nodes_own_and_come_off_again() {
    const OWN: &str = "text-align: right";
    let cases: &[(&[List], List)] = &[
        // Over the node's own, and beside it.
        (
            &[&[("data-x", "deco"), ("data-y", "new"), ("title", "")]],
            &[
                ("data-x", "deco"),
                ("data-y", "new"),
                ("title", ""),
                ("style", OWN),
            ],
        ),
        // The later decoration wins, whatever the earlier one says.
        (
            &[
                &[("title", "a"), ("role", "note"), ("class", "c")],
                &[("title", "b"), ("data-x", "deco"), ("class", "d c")],
            ],
            &[
                ("title", "b"),
                ("role", "note"),
                ("data-x", "deco"),
                ("class", "c d"),
                ("style", OWN),
            ],
        ),
        // Declarations join, in order, after the view's own.
        (
            &[
                &[("style", "color: red;")],
                &[("style", "text-align: left; color: blue")],
            ],
            &[
                ("data-x", "own"),
                (
                    "style",
                    "text-align: right; color: red; text-align: left; color: blue",
                ),
            ],
        ),
        // Nothing to add.
        (&[&[("style", " ; ")]], &[("data-x", "own"), ("style", OWN)]),
        // Left out where the decoration was built; the rest of it stands.
        (
            &[&[
                ("id", "i"),
                ("contenteditable", "true"),
                ("data-rid", "7"),
                ("data-pm-type", "x"),
                ("onclick", "x"),
                ("title", "t"),
            ]],
            &[("data-x", "own"), ("title", "t"), ("style", OWN)],
        ),
    ];
    let p = marked();
    let host = p.host("paragraph", 0);
    let check = |want: List, ctx: &str| {
        for name in [
            "class",
            "style",
            "title",
            "role",
            "data-x",
            "data-y",
            "id",
            "contenteditable",
            "data-rid",
            "onclick",
        ] {
            let want = want.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
            assert_eq!(attr(&p, host, name).as_deref(), want, "{name}: {ctx}");
        }
        assert_eq!(
            attr(&p, host, "data-pm-type").as_deref(),
            Some("paragraph"),
            "{ctx}"
        );
    };
    let own: List = &[("data-x", "own"), ("style", OWN)];
    check(own, "before");
    let asks = |lists: &[List]| lists.iter().map(|l| Ask::With(0, l)).collect::<Vec<_>>();
    for (lists, want) in cases {
        p.ask(&asks(lists));
        check(want, &format!("{lists:?}"));
        p.ask(&[]);
        check(own, &format!("after {lists:?}"));
    }
    // And from each straight to the next.
    for (lists, want) in cases.iter().chain(cases.iter().rev()) {
        p.ask(&asks(lists));
        check(want, &format!("next {lists:?}"));
    }
}

#[test]
fn the_views_own_writes_and_the_decorations_leave_each_other_standing() {
    let p = marked();
    let host = p.host("paragraph", 0);
    let style = || attr(&p, host, "style");
    p.ask(&[Ask::With(
        0,
        &[
            ("style", "text-align: left; color: red"),
            ("data-x", "deco"),
        ],
    )]);
    // The node's own values change under the decoration.
    assert!(p.handle.command("setTextAlignCenter"));
    assert!(p.handle.command("indent"));
    assert!(p.handle.set_block_data_attr("data-x", Some("own2")));
    let indent = "margin-left: calc(var(--rinch-editor-indent-step, 2em) * 1)";
    assert_eq!(p.host("paragraph", 0), host, "precondition: same element");
    assert_eq!(
        style().unwrap(),
        format!("text-align: center; {indent}; text-align: left; color: red")
    );
    assert_eq!(attr(&p, host, "data-x").as_deref(), Some("deco"));
    p.ask(&[]);
    assert_eq!(style().unwrap(), format!("text-align: center; {indent}"));
    assert_eq!(attr(&p, host, "data-x").as_deref(), Some("own2"));
    // One the node loses meanwhile does not come back.
    p.ask(&[Ask::With(
        0,
        &[("style", "margin-left: 0"), ("data-x", "d")],
    )]);
    assert!(p.handle.command("outdent"));
    assert!(p.handle.set_block_data_attr("data-x", None));
    assert_eq!(style().unwrap(), "text-align: center; margin-left: 0");
    p.ask(&[]);
    assert_eq!(style().unwrap(), "text-align: center");
    assert_eq!(attr(&p, host, "data-x"), None);
}

#[test]
fn what_something_else_wrote_meanwhile_stays() {
    let p = marked();
    let el = p.handle_for(p.host("paragraph", 0));
    p.ask(&[Ask::With(
        0,
        &[
            ("style", "text-align: left; color: red"),
            ("title", "deco"),
            ("role", "note"),
        ],
    )]);
    el.set_attribute("title", "theirs");
    el.remove_attribute("role");
    // This writer keeps one declaration per property, so the element's own
    // `text-align` is gone from the attribute.
    el.set_style("width", "9px");
    p.ask(&[]);
    assert_eq!(
        el.get_attribute("style").as_deref(),
        Some("text-align: right; width: 9px")
    );
    assert_eq!(el.get_attribute("title").as_deref(), Some("theirs"));
    assert_eq!(el.get_attribute("role"), None);
}

#[test]
fn attributes_follow_a_retag_and_leave_a_reused_element() {
    const LIST: List = &[("style", "color: red"), ("title", "t"), ("data-y", "1")];
    let p = marked();
    p.ask(&[Ask::With(0, LIST)]);
    let old = p.host("paragraph", 0);
    assert!(p.handle.command("setHeading2"));
    let host = p.host("heading", 0);
    assert_ne!(host, old, "precondition: a new element");
    assert_eq!(attr(&p, host, "title").as_deref(), Some("t"));
    p.assert_fresh("retag");
    assert!(p.handle.command("undo"));
    p.assert_fresh("undo");
    // Another node comes to stand first, then goes: elements are re-used for
    // the nodes after it, and only the first is decorated.
    for insert in [true, false] {
        assert!(p.handle.update(|st| {
            let mut tr = st.tr();
            if insert {
                let copy = rinch_editor_core::Fragment::from_node(st.doc.child(1).clone());
                tr.replace_with(0, 0, copy).ok()?;
            } else {
                tr.delete(0, st.doc.child(0).node_size()).ok()?;
            }
            Some(tr)
        }));
        let titled: Vec<_> = (0..p.handle.doc().child_count())
            .map(|n| attr(&p, p.host("paragraph", n), "title").is_some())
            .collect();
        assert!(titled[0] && !titled[1..].contains(&true), "{titled:?}");
        p.assert_fresh("first block changed");
    }
}

#[test]
fn a_cells_placement_and_a_tables_columns_survive_their_decorations() {
    let p = page("<table><tr><td><p>a</p></td><td><p>b</p></td></tr></table>");
    // 0 table, 1 row, 2 cell, 3 its paragraph, 4 the cell "b", which is 6 once
    // a column stands before the first: its element stays and is placed anew.
    const CELL: List = &[("style", "grid-column: 1 / 2; color: blue")];
    let asks = [
        Ask::With(0, &[("style", "color: red")]),
        Ask::With(4, CELL),
        Ask::With(6, CELL),
    ];
    p.ask(&asks);
    let cell = p.host("table_cell", 1);
    p.handle.set_selection(Selection::cursor(Pos(4)));
    assert!(p.handle.command("addColumnBefore"));
    assert_eq!(p.host("table_cell", 2), cell, "precondition: same element");
    p.assert_fresh("column added, decorated");
    let table = p.host("table", 0);
    let columns = "grid-template-columns: repeat(3, minmax(0, 1fr))";
    assert_eq!(
        attr(&p, table, "style").unwrap(),
        format!("{columns}; color: red")
    );
    p.ask(&[]);
    p.assert_fresh("undecorated");
    assert_eq!(attr(&p, table, "style").unwrap(), columns);
}

#[test]
fn a_node_views_host_keeps_the_attributes_through_mount_and_unmount() {
    let p = page("<p>a<img src=\"x.png\" data-x=\"own\">b</p>");
    // 0 is the paragraph.
    p.ask(&[Ask::With(
        1,
        &[("style", "color: red"), ("data-x", "deco"), ("title", "t")],
    )]);
    let img = p.host("image", 0);
    let state = || {
        let host = p.host("image", 0);
        ["style", "data-x", "title"].map(|a| attr(&p, host, a))
    };
    let some = |s: &str| Some(s.to_string());
    let on_img = [some("color: red"), some("deco"), some("t")];
    assert_eq!(state(), on_img);
    let mounted = p.handle.register_node_view(view("image"));
    assert_ne!(p.host("image", 0), img, "precondition: the host is swapped");
    let span = "display: inline-block";
    assert_eq!(
        state(),
        [
            some(&format!("{span}; color: red")),
            some("deco"),
            some("t")
        ]
    );
    p.ask(&[]);
    assert_eq!(state(), [some(span), some("own"), None]);
    p.ask(&[Ask::With(
        1,
        &[("style", "color: red"), ("data-x", "deco"), ("title", "t")],
    )]);
    drop(mounted);
    assert_eq!(state(), on_img);
    p.ask(&[]);
    assert_eq!(state(), [None, some("own"), None]);
}

/// A decoration is the view's alone: the document's HTML, a copy of it and the
/// shared document are what they are without one.
#[test]
fn attributes_leave_no_trace_outside_the_view() {
    const LIST: List = &[
        ("class", "deco-class"),
        ("style", "color: red"),
        ("title", "deco-title"),
        ("data-x", "deco"),
        ("data-y", "deco-y"),
    ];
    let p = marked();
    #[cfg(feature = "collaboration")]
    let sent = {
        let sent = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = sent.clone();
        p.handle
            .start_collaboration_host(move |_| count.set(count.get() + 1))
            .expect("a session");
        sent
    };
    let out = || {
        let end = p.handle.doc().content_size();
        p.handle
            .set_selection(Selection::text(Pos(1), Pos(end - 1)));
        (
            node_to_html(&p.handle.doc()),
            p.handle.selection_clipboard().expect("a selection"),
        )
    };
    let before = (p.handle.doc(), out());
    #[cfg(feature = "collaboration")]
    let shared = p.handle.collab_snapshot();
    p.ask(&[Ask::With(0, LIST), Ask::With(1, LIST)]);
    assert_eq!(
        attr(&p, p.host("paragraph", 0), "data-x").as_deref(),
        Some("deco"),
        "precondition: drawn"
    );
    assert!(p.handle.doc().same_ref(&before.0));
    assert_eq!(out(), before.1);
    #[cfg(feature = "collaboration")]
    {
        assert_eq!(p.handle.collab_snapshot(), shared);
        assert_eq!(sent.get(), 0, "nothing sent to peers");
    }
    // An edit of the decorated block carries the node's own values only.
    p.handle.set_selection(Selection::cursor(Pos(2)));
    assert!(p.handle.command("enter"));
    let html = node_to_html(&p.handle.doc());
    assert!(html.contains("data-x=\"own\""), "{html}");
    assert!(!html.contains("deco"), "{html}");
}
