//! Marks, block types, wrapping, links and the toolbar queries.

use super::*;
use crate::command::Command;
use crate::model::Mark;
use crate::{MarkSpec, NodeSpec};

#[test]
fn select_all_spans_the_document() {
    let state = editor("hello");
    let out = state.run("selectAll").expect("selectAll always applies");
    // doc > paragraph > "hello": content runs 1..6.
    assert_eq!((out.selection.from().0, out.selection.to().0), (1, 6));
    // Idempotent — still applies (consumes the key) when already fully selected.
    assert!(out.run("selectAll").is_some());
}

#[test]
fn toggle_bold_over_range() {
    let mut state = editor("abcd");
    state.selection = Selection::text(Pos(1), Pos(5)); // whole "abcd"
    let next = state.run("toggleBold").expect("toggleBold applies");
    let bolded = next
        .doc
        .child(0)
        .content()
        .iter()
        .all(|n| n.marks().iter().any(|m| m.type_name() == "bold"));
    assert!(bolded, "whole range should be bold");
    // toggling again removes it
    let cleared = next.run("toggleBold").unwrap();
    assert!(!range_has_mark(
        &cleared.doc,
        1,
        5,
        cleared.schema().mark_type("bold").unwrap()
    ));
}

#[test]
fn cursor_bold_then_type_is_bold() {
    // audit S2 — toggle bold at a collapsed cursor sets stored marks; typing applies them
    let mut state = editor("ab");
    state.selection = Selection::cursor(Pos(3)); // end of "ab"
    let state = state
        .run("toggleBold")
        .expect("toggleBold (cursor) applies");
    assert!(is_mark_active(
        &state,
        state.schema().mark_type("bold").unwrap()
    ));
    let mut tr = state.tr();
    tr.insert_text("X").unwrap();
    let state = state.apply(tr);
    let x_is_bold = state
        .doc
        .child(0)
        .content()
        .iter()
        .any(|n| n.text() == Some("X") && n.marks().iter().any(|m| m.type_name() == "bold"));
    assert!(x_is_bold, "typed X after cursor-bold should be bold");
}

#[test]
fn set_heading_and_back_to_paragraph() {
    let state = editor("title");
    let h = state.run("setHeading2").expect("setHeading2 applies");
    assert_eq!(h.doc.child(0).type_name(), "heading");
    assert_eq!(h.doc.child(0).attrs().get_int("level"), Some(2));
    // setHeading2 again is a no-op (already that markup) → not applicable
    assert!(!h.can_run("setHeading2"));
    let p = h.run("setParagraph").expect("setParagraph applies");
    assert_eq!(p.doc.child(0).type_name(), "paragraph");
}

#[test]
fn wrap_blockquote_and_lift_back() {
    let state = editor("x");
    let bq = state.run("wrapInBlockquote").expect("wrap applies");
    assert_eq!(bq.doc.child(0).type_name(), "blockquote");
    assert!(in_node_type(&bq, "blockquote"));
    let lifted = bq.run("liftListItem").expect("lift applies");
    assert_eq!(lifted.doc.child(0).type_name(), "paragraph");
}

#[test]
fn toggle_bullet_list_and_back() {
    let state = editor("item");
    let list = state.run("toggleBulletList").expect("wrap into list");
    assert_eq!(list.doc.child(0).type_name(), "bullet_list");
    assert_eq!(list.doc.child(0).child(0).type_name(), "list_item");
    assert!(in_node_type(&list, "bullet_list"));
    // toggling again lifts out of the list
    let back = list.run("toggleBulletList").expect("lift out of list");
    assert!(!in_node_type(&back, "bullet_list"));
    assert_eq!(back.doc.child(0).type_name(), "paragraph");
}

#[test]
fn link_command_adds_and_removes() {
    let mut state = editor("abcd");
    state.selection = Selection::text(Pos(1), Pos(5));
    let cmd = toggle_link("https://x.test".into());
    let linked = state.run_command(&cmd).expect("link applies");
    let has_link = linked.doc.child(0).content().iter().any(|n| {
        n.marks()
            .iter()
            .any(|m| m.type_name() == "link" && m.attrs.get_str("href") == Some("https://x.test"))
    });
    assert!(has_link);
    let unlinked = linked.run("removeLink").expect("removeLink applies");
    assert!(!range_has_mark(
        &unlinked.doc,
        1,
        5,
        unlinked.schema().mark_type("link").unwrap()
    ));
}

#[test]
fn toolbar_queries_read_state() {
    let mut state = editor("abcd");
    state.selection = Selection::text(Pos(1), Pos(5));
    let bold = state.run("toggleBold").unwrap();
    assert!(is_mark_active(
        &bold,
        bold.schema().mark_type("bold").unwrap()
    ));
    assert_eq!(
        current_block_type(&bold).map(|t| t.name().to_string()),
        Some("paragraph".to_string())
    );
    let listed = bold.run("toggleBulletList").unwrap();
    assert!(in_node_type(&listed, "bullet_list"));
    // inside a list the textblock is still a paragraph (A6's point)
    assert_eq!(
        current_block_type(&listed).map(|t| t.name().to_string()),
        Some("paragraph".to_string())
    );
}

/// A code block allows no marks: every mark command asks that before it applies
/// (#3010). Only adding asks: a mark an older document has there can go.
#[test]
fn mark_commands_ask_the_parent_whether_it_allows_the_mark() {
    let s = Rc::new(Schema::starter_kit());
    let code = s
        .branch("code_block", Fragment::from_node(s.text("ab").unwrap()))
        .unwrap();
    // code_block "ab" at 0..4, paragraph "cd" at 4..8.
    let doc = s
        .branch("doc", Fragment::from_children(vec![code, p_of(&s, "cd")]))
        .unwrap();
    let in_code = state_of(doc, s.clone(), 2);
    let mut within_code = in_code.clone();
    within_code.selection = Selection::text(Pos(1), Pos(3));
    let mut mixed = in_code.clone();
    mixed.selection = Selection::text(Pos(1), Pos(7));

    let toggles = [
        ("toggleBold", "bold"),
        ("toggleItalic", "italic"),
        ("toggleUnderline", "underline"),
        ("toggleStrike", "strike"),
        ("toggleCode", "code"),
        ("toggleSubscript", "subscript"),
        ("toggleSuperscript", "superscript"),
        ("toggleHighlight", "highlight"),
    ];
    let mut commands: Vec<(Command, &str)> = toggles
        .iter()
        .map(|&(name, mark)| (in_code.command(name).unwrap(), mark))
        .collect();
    commands.push((toggle_link("https://x.test".into()), "link"));

    for (cmd, mark) in &commands {
        let mt = in_code.schema().mark_type(mark).unwrap().clone();
        for state in [&in_code, &within_code] {
            assert!(!state.command_applies(cmd), "{mark} in a code block");
            assert!(state.run_command(cmd).is_none(), "{mark} dispatched");
        }
        // Stored by hand or through the transaction, it neither shows as active
        // nor reaches the text typed there.
        let mut tr = in_code.tr();
        tr.add_stored_mark(Mark::simple(mt.clone()));
        assert!(!tr.stored_marks_set(), "{mark} stored");
        tr.set_stored_marks(Some(vec![Mark::simple(mt.clone())]));
        let stored = in_code.apply(tr);
        assert!(!is_mark_active(&stored, &mt), "{mark} active");
        let mut tr = stored.tr();
        tr.insert_text("X").unwrap();
        assert!(!doc_has_mark(&stored.apply(tr).doc, mark), "{mark} typed");

        // A link needs a range; the rest mark only the paragraph of a mix.
        let marked = mixed.run_command(cmd).expect("the paragraph allows it");
        assert!(!range_has_mark(&marked.doc, 1, 3, &mt), "{mark} on code");
        assert!(range_has_mark(&marked.doc, 5, 7, &mt), "{mark} on text");
        assert!(is_mark_active(&marked, &mt));

        // Already in the code block, as only a transaction can bring it (a load
        // clears it, below): shown, and removed by the same command.
        let old = Mark::simple(mt.clone());
        let text = s.text_with_marks("ab", vec![old]).unwrap();
        let code = s.branch("code_block", Fragment::from_node(text)).unwrap();
        let doc = s.branch("doc", Fragment::from_node(code)).unwrap();
        let mut old = state_of(doc.clone(), s.clone(), 2);
        assert!(!doc_has_mark(&old.doc, mark), "{mark} loaded");
        assert_eq!(all_text(&old.doc), "ab");
        old.doc = doc;
        // At a cursor the toggle clears what would be typed, once; a link
        // command needs a range.
        if *mark != "link" {
            assert!(is_mark_active(&old, &mt), "{mark} at a cursor on it");
            let off = old.run_command(cmd).expect("a cursor on it");
            assert!(!is_mark_active(&off, &mt), "{mark} still on");
            assert!(!off.command_applies(cmd), "{mark} back on");
        }
        old.selection = Selection::text(Pos(1), Pos(3));
        assert!(is_mark_active(&old, &mt), "{mark} in a range");
        assert!(old.command_applies(cmd), "{mark} can go");
        let off = old.run_command(cmd).expect("a range on it");
        assert!(!doc_has_mark(&off.doc, mark), "{mark} left behind");
        assert!(!off.command_applies(cmd), "{mark} added back");
    }

    // An older document's code block with a marked word and a hard break (#3973):
    // both are gone once loaded, so typing and undo work there.
    let bold = || vec![Mark::simple(s.mark_type("bold").unwrap().clone())];
    let content = vec![
        s.text("a").unwrap(),
        s.text_with_marks("b", bold()).unwrap(),
        s.branch("hard_break", Fragment::empty())
            .unwrap()
            .with_marks(bold()),
        s.text("c").unwrap(),
    ];
    let code = s
        .branch("code_block", Fragment::from_children(content))
        .unwrap();
    let stored = s.branch("doc", Fragment::from_node(code)).unwrap();
    let loaded = EditorState::create(s.clone(), stored.clone(), default_plugins());
    let clean = s
        .branch("code_block", Fragment::from_node(s.text("ab\nc").unwrap()))
        .unwrap();
    assert_eq!(*loaded.doc.child(0), clean);
    assert!(loaded.run("undo").is_none(), "a load is no undo step");
    #[cfg(feature = "serde")]
    assert_eq!(
        s.node_from_doc(&stored.to_doc().unwrap()).unwrap(),
        loaded.doc
    );
    let mut tr = loaded.tr();
    tr.set_selection(Selection::cursor(Pos(3)));
    tr.insert_text("X").unwrap();
    let typed = loaded.apply(tr);
    assert_eq!(all_text(&typed.doc), "abX\nc");
    assert_eq!(typed.run("undo").expect("undo").doc, loaded.doc);

    // The node asked is the one that holds the inline content, whatever it is:
    // the document, a table cell, a block that takes pictures only.
    let node = |name: &str, content: &str| NodeSpec::builder(name).content(content).build();
    let schema = |root: &str| {
        Rc::new(
            Schema::builder()
                .node("doc", node("doc", root))
                .node("table", node("table", "table_row+"))
                .node("table_row", node("table_row", "table_cell+"))
                .node(
                    "table_cell",
                    NodeSpec::builder("table_cell")
                        .content("text*")
                        .group("cell")
                        .build(),
                )
                .node("pictures", node("pictures", "image*"))
                .node("text", NodeSpec::builder("text").inline().build())
                .node("image", NodeSpec::builder("image").inline().atom().build())
                .mark("bold", MarkSpec::simple("bold"))
                .build(),
        )
    };
    let nest = |s: &Schema, names: &[&str], leaf: Node| {
        names.iter().fold(leaf, |inner, name| {
            s.branch(name, Fragment::from_node(inner)).unwrap()
        })
    };
    let (text_root, table, pictures) = (schema("text*"), schema("table"), schema("pictures"));
    let cases = [
        (
            "a root that holds text",
            nest(&text_root, &["doc"], text_root.text("abcd").unwrap()),
            text_root,
            Selection::text(Pos(1), Pos(3)),
        ),
        (
            "a cell that holds text",
            nest(
                &table,
                &["table_cell", "table_row", "table", "doc"],
                table.text("ab").unwrap(),
            ),
            table,
            Selection::cell(Pos(2), Pos(2)),
        ),
        (
            "a picture in a block of pictures",
            nest(
                &pictures,
                &["pictures", "doc"],
                pictures.branch("image", Fragment::empty()).unwrap(),
            ),
            pictures,
            Selection::Node(crate::selection::NodeSelection {
                anchor: Pos(1),
                head: Pos(2),
            }),
        ),
    ];
    for (what, doc, s, selection) in cases {
        let mut state = state_of(doc, s, 0);
        state.selection = selection;
        let bold = state.run_command(&toggle_mark("bold")).expect(what);
        assert!(doc_has_mark(&bold.doc, "bold"), "{what}");
        let plain = bold.run_command(&toggle_mark("bold")).expect(what);
        assert!(!doc_has_mark(&plain.doc, "bold"), "{what}: off again");
    }
}
