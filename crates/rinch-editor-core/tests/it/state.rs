//! M4 acceptance tests, driven through the **public** state API (no view) — the
//! design's M4 test list: type → bold a range → undo → redo; stored-marks "cursor
//! bold then type"; typing coalesces into one undo group; markdown input rules;
//! toolbar queries read state.

use rinch_editor_core::commands::{current_block_type, in_node_type, is_mark_active};
use rinch_editor_core::schema::AttrSpec;
use rinch_editor_core::*;
use std::rc::Rc;

fn editor(text: &str) -> EditorState {
    let schema = Rc::new(Schema::starter_kit());
    let para = schema
        .branch("paragraph", Fragment::from_node(schema.text(text).unwrap()))
        .unwrap();
    let doc = schema.branch("doc", Fragment::from_node(para)).unwrap();
    EditorState::create(schema, doc, default_plugins())
}

fn empty_editor() -> EditorState {
    let schema = Rc::new(Schema::starter_kit());
    let para = schema.branch("paragraph", Fragment::empty()).unwrap();
    let doc = schema.branch("doc", Fragment::from_node(para)).unwrap();
    EditorState::create(schema, doc, default_plugins())
}

fn all_text(node: &Node) -> String {
    if let Some(t) = node.text() {
        return t.to_string();
    }
    node.content().iter().map(all_text).collect()
}

/// Type text at the current selection (the view's printable-key path).
fn type_text(state: &EditorState, text: &str) -> EditorState {
    let mut tr = state.tr();
    tr.insert_text(text).unwrap();
    state.apply(tr)
}

#[test]
fn type_bold_undo_redo_end_to_end() {
    // type "hi", bold it, undo (removes bold), undo (removes typing), redo, redo
    let mut state = empty_editor();
    state.selection = Selection::cursor(Pos(1));
    state = type_text(&state, "h");
    state = type_text(&state, "i");
    assert_eq!(all_text(&state.doc), "hi");

    // select the whole word and bold it
    state.selection = Selection::text(Pos(1), Pos(3));
    state = state.run("toggleBold").expect("bold applies");
    let bold = state.schema().mark_type("bold").unwrap().clone();
    assert!(is_mark_active(&state, &bold));

    // undo bold (its own group) → text remains, no bold
    state = state.run("undo").expect("undo bold");
    assert_eq!(all_text(&state.doc), "hi");
    assert!(!is_mark_active(&state, &bold));

    // undo typing (coalesced into one group) → empty
    state = state.run("undo").expect("undo typing");
    assert_eq!(all_text(&state.doc), "");

    // redo typing, redo bold
    state = state.run("redo").expect("redo typing");
    assert_eq!(all_text(&state.doc), "hi");
    state = state.run("redo").expect("redo bold");
    assert!(is_mark_active(&state, &bold));
}

#[test]
fn stored_marks_cursor_bold_then_type() {
    // audit S2: bold with a collapsed cursor, then type → the typed text is bold
    let mut state = editor("ab");
    state.selection = Selection::cursor(Pos(3)); // end of "ab"
    state = state.run("toggleBold").expect("toggleBold (cursor)");
    let bold = state.schema().mark_type("bold").unwrap().clone();
    assert!(
        is_mark_active(&state, &bold),
        "stored bold is active at the cursor"
    );

    state = type_text(&state, "C");
    let c_is_bold = state
        .doc
        .child(0)
        .content()
        .iter()
        .any(|n| n.text() == Some("C") && n.marks().iter().any(|m| m.type_name() == "bold"));
    assert!(c_is_bold, "typed text after cursor-bold is bold");
    // ...and continuing to type stays bold (inherited from the bold run)
    state = type_text(&state, "D");
    let d_is_bold = state
        .doc
        .child(0)
        .content()
        .iter()
        .any(|n| n.text() == Some("CD") && n.marks().iter().any(|m| m.type_name() == "bold"));
    assert!(d_is_bold);
}

#[test]
fn typing_is_one_undo_group_via_keymap() {
    // resolve the keymap binding for Mod-z to confirm the keymap aggregates plugins
    let state = empty_editor();
    let undo_binding = KeyBinding::parse("Mod-z").unwrap();
    assert_eq!(state.keymap().command_for(&undo_binding), Some("undo"));
    let bold_binding = KeyBinding::parse("Mod-b").unwrap();
    assert_eq!(
        state.keymap().command_for(&bold_binding),
        Some("toggleBold")
    );
}

#[test]
fn markdown_heading_input_rule_via_public_api() {
    // type "##" then a space → the input rule turns the block into an <h2>
    let mut state = empty_editor();
    state.selection = Selection::cursor(Pos(1));
    state = type_text(&state, "#");
    state = type_text(&state, "#");
    assert_eq!(all_text(&state.doc), "##");

    // the view runs input rules before the plain insert of " "
    let pos = state.selection.from().0;
    let tr =
        apply_input_rules(&state, state.input_rules(), pos, " ").expect("heading input rule fires");
    state = state.apply(tr);
    assert_eq!(state.doc.child(0).type_name(), "heading");
    assert_eq!(state.doc.child(0).attrs().get_int("level"), Some(2));

    // undo the rule → back to a paragraph with "##"
    state = state.run("undo").expect("undo the input rule");
    assert_eq!(state.doc.child(0).type_name(), "paragraph");
    assert_eq!(all_text(&state.doc), "##");
}

#[test]
fn bullet_list_input_rule_and_block_queries() {
    let mut state = empty_editor();
    state.selection = Selection::cursor(Pos(1));
    state = type_text(&state, "-");
    let pos = state.selection.from().0;
    let tr = apply_input_rules(&state, state.input_rules(), pos, " ").expect("bullet rule fires");
    state = state.apply(tr);
    assert!(in_node_type(&state, "bullet_list"));
    // the inner textblock is still a paragraph (A6: List button needs in_node_type)
    assert_eq!(
        current_block_type(&state).map(|t| t.name().to_string()),
        Some("paragraph".to_string())
    );
}

#[test]
fn toolbar_queries_drive_button_states() {
    let mut state = editor("hello world");
    // no selection mark active initially
    let bold = state.schema().mark_type("bold").unwrap().clone();
    state.selection = Selection::text(Pos(1), Pos(6)); // "hello"
    assert!(!is_mark_active(&state, &bold));
    let state = state.run("toggleBold").unwrap();
    assert!(is_mark_active(&state, &bold));
    // commands report applicability without performing an edit
    assert!(state.can_run("toggleItalic"));
    assert!(state.can_run("wrapInBlockquote"));
}

#[test]
fn apply_is_pure_old_state_unchanged() {
    // applying a transaction returns a NEW state; the old one is untouched
    let state = editor("ab");
    let before_text = all_text(&state.doc);
    let next = type_text(&state, "X");
    assert_eq!(all_text(&state.doc), before_text, "old state is immutable");
    assert_ne!(all_text(&next.doc), before_text);
}

#[cfg(feature = "serde")]
#[test]
fn doc_json_round_trips_an_edited_document() {
    // M3 serialization still round-trips a document the state layer produced
    let mut state = empty_editor();
    state.selection = Selection::cursor(Pos(1));
    state = type_text(&state, "x");
    state.selection = Selection::text(Pos(1), Pos(2));
    state = state.run("toggleBold").unwrap();

    let doc_node = state.doc.to_doc().expect("serialize to DocNode");
    let restored = state
        .schema()
        .node_from_doc(&doc_node)
        .expect("deserialize");
    assert_eq!(restored, state.doc, "DocNode round-trip is lossless");
}

// -- stored documents the schema forbids (#3988) -------------------------------

fn node(s: &Schema, name: &str, children: Vec<Node>) -> Node {
    s.branch(name, Fragment::from_children(children)).unwrap()
}

fn text_in(s: &Schema, name: &str, text: &str) -> Node {
    node(s, name, vec![s.text(text).unwrap()])
}

fn picture(s: &Schema, src: &str) -> Node {
    let attrs = Attrs::from_iter([("src", AttrValue::from(src))]);
    s.create_node("image", attrs, Fragment::empty()).unwrap()
}

/// `node` as `name(child child)`, text in quotes, a picture by its `src`.
fn shape(node: &Node) -> String {
    if let Some(text) = node.text() {
        return format!("{text:?}");
    }
    if let Some(AttrValue::Str(src)) = node.attrs().get("src") {
        return format!("[{src}]");
    }
    let inside: Vec<String> = node.content().iter().map(shape).collect();
    format!("{}({})", node.type_name(), inside.join(" "))
}

fn load(s: &Rc<Schema>, blocks: Vec<Node>) -> EditorState {
    EditorState::create(s.clone(), node(s, "doc", blocks), default_plugins())
}

/// A picture in a code block moves into a paragraph of its own, the block split
/// around it, wherever the block is; the document then edits, undoes and reloads as
/// any other.
#[test]
fn a_picture_in_a_code_block_moves_out_on_load() {
    let s = Rc::new(Schema::starter_kit());
    let (t, p) = (|x: &str| s.text(x).unwrap(), |x: &str| picture(&s, x));
    let code = |inside: Vec<Node>| node(&s, "code_block", inside);
    let split = r#"code_block("a") paragraph([1] [2]) code_block("b") paragraph([3])"#;
    let mixed = || code(vec![t("a"), p("1"), p("2"), t("b"), p("3")]);
    let after = || text_in(&s, "paragraph", "z");

    let state = load(&s, vec![mixed(), after()]);
    assert_eq!(shape(&state.doc), format!(r#"doc({split} paragraph("z"))"#));
    assert!(state.run("undo").is_none(), "a load is no undo step");
    let alone = load(&s, vec![code(vec![p("1")])]);
    assert_eq!(shape(&alone.doc), "doc(paragraph([1]))");
    let item = node(&s, "list_item", vec![after(), mixed()]);
    let nested = node(&s, "blockquote", vec![node(&s, "bullet_list", vec![item])]);
    assert_eq!(
        shape(&load(&s, vec![nested]).doc),
        format!(r#"doc(blockquote(bullet_list(list_item(paragraph("z") {split}))))"#)
    );
    // Its link goes with it: the paragraph allows what the code block does not.
    let link = s.mark_type("link").unwrap().clone();
    let link = Mark::new(link, Attrs::from_iter([("href", AttrValue::from("u"))]));
    let linked = load(&s, vec![code(vec![p("1").with_marks(vec![link.clone()])])]);
    assert_eq!(linked.doc.child(0).child(0).marks(), [link]);

    #[cfg(feature = "serde")]
    {
        let stored = node(&s, "doc", vec![mixed(), after()]);
        let read = s.node_from_doc(&stored.to_doc().unwrap()).unwrap();
        assert_eq!(read, state.doc);
        let again = s.node_from_doc(&read.to_doc().unwrap()).unwrap();
        assert_eq!(again, read, "what was moved is not moved again");
    }
    let typed = type_text(&state, "X");
    assert!(shape(&typed.doc).starts_with(r#"doc(code_block("Xa")"#));
    assert_eq!(typed.run("undo").unwrap().doc, state.doc);

    // Nothing to do: the very same document.
    let clean = node(&s, "doc", vec![text_in(&s, "code_block", "a"), after()]);
    let kept = EditorState::create(s.clone(), clean.clone(), default_plugins());
    assert!(kept.doc.same_ref(&clean));
}

/// Where the block's own parent takes no paragraph, the picture goes behind the
/// nearest node whose parent does; where nothing does, it stays, and everything
/// around it can be edited, taken away and put back.
#[test]
fn a_picture_with_no_place_beside_its_block_goes_further_out_or_stays() {
    let spec = |name: &str, content: &str| NodeSpec::builder(name).content(content).build();
    let schema = |root: &str| {
        let image = NodeSpec::builder("image")
            .inline()
            .attr("src", AttrSpec::required());
        Rc::new(
            Schema::builder()
                .node("doc", spec("doc", root))
                .node("figure", spec("figure", "code_block+"))
                .node(
                    "code_block",
                    NodeSpec::builder("code_block")
                        .content("text*")
                        .code(true)
                        .build(),
                )
                .node("paragraph", spec("paragraph", "image*"))
                .node("line", spec("line", "inline*"))
                .node(
                    "text",
                    NodeSpec::builder("text").inline().group("inline").build(),
                )
                .node("image", image.group("inline").build())
                .build(),
        )
    };
    let blocks = |s: &Schema| {
        let inside = vec![s.text("ab").unwrap(), picture(s, "1"), s.text("c").unwrap()];
        let code = node(s, "code_block", inside);
        vec![node(s, "figure", vec![code, text_in(s, "code_block", "d")])]
    };
    let s = schema("figure line*");
    assert_eq!(
        shape(&load(&s, blocks(&s)).doc),
        r#"doc(figure(code_block("abc") code_block("d")) line([1]))"#
    );

    let s = schema("figure+");
    let state = load(&s, blocks(&s));
    let whole = r#"doc(figure(code_block("ab" [1] "c") code_block("d")))"#;
    assert_eq!(shape(&state.doc), whole);
    edit_everywhere(&state, whole);
    // One more of them is refused.
    let mut tr = state.tr();
    let one = Fragment::from_node(picture(&s, "2"));
    assert!(tr.replace_with(3, 3, one).is_err());
    assert!(!tr.doc_changed());
}

/// Every gesture, at every caret and over every range: typing always applies, and
/// whatever applies is undone to the same document and redone to the same result.
fn edit_everywhere(state: &EditorState, what: &str) {
    let size = state.doc.content_size();
    let at = |from: usize, to: usize| {
        let mut tr = state.tr();
        tr.set_selection(Selection::text(Pos(from), Pos(to)));
        state.apply(tr)
    };
    let back_and_forth = |next: EditorState, how: &str| {
        let undone = next
            .run("undo")
            .unwrap_or_else(|| panic!("{what} {how}: undo"));
        assert_eq!(
            shape(&undone.doc),
            shape(&state.doc),
            "{what} {how}: undone"
        );
        assert_eq!(undone.doc, state.doc, "{what} {how}: undone");
        let redone = undone
            .run("redo")
            .unwrap_or_else(|| panic!("{what} {how}: redo"));
        assert_eq!(redone.doc, next.doc, "{what} {how}: redone");
    };
    let is_text = |pos: usize| state.doc.resolve(Pos(pos)).unwrap().parent().is_textblock();
    for from in (0..=size).filter(|&p| is_text(p)) {
        let caret = at(from, from);
        back_and_forth(type_text(&caret, "X"), &format!("type at {from}"));
        let enter = ["newlineInCode", "splitListItem", "splitBlock"]
            .iter()
            .find_map(|name| caret.run(name));
        let enter = enter.unwrap_or_else(|| panic!("{what}: Enter at {from}"));
        back_and_forth(enter, &format!("Enter at {from}"));
        for name in [
            "joinBackward",
            "joinForward",
            "liftListItem",
            "wrapInBlockquote",
        ] {
            if let Some(next) = caret.run(name)
                && next.doc != state.doc
            {
                back_and_forth(next, &format!("{name} at {from}"));
            }
        }
        for to in (from + 1..=size).filter(|&p| is_text(p)) {
            let mut tr = at(from, to).tr();
            if tr.delete(from, to).is_ok() {
                back_and_forth(state.apply(tr), &format!("delete {from}..{to}"));
            }
        }
    }
    // Every node taken away whole, where what is left is allowed.
    let mut nodes = Vec::new();
    state.doc.nodes_between(0, size, &mut |n, pos, _| {
        nodes.push((pos, pos + n.node_size()));
        true
    });
    for (from, to) in nodes {
        let mut tr = state.tr();
        if tr.replace(from, to, Slice::empty()).is_ok() {
            back_and_forth(state.apply(tr), &format!("cut {from}..{to}"));
        }
    }
}

/// A block whose parent does not take it stays where it is, and the document can be
/// edited everywhere, beside it and in it.
#[test]
fn a_block_in_the_wrong_parent_can_be_edited_around() {
    let s = Rc::new(Schema::starter_kit());
    let p = |x: &str| text_in(&s, "paragraph", x);
    let n = |name: &str, inside: Vec<Node>| node(&s, name, inside);
    let head = || text_in(&s, "heading", "hd");
    let cases = vec![
        vec![n(
            "bullet_list",
            vec![n("list_item", vec![head()]), n("list_item", vec![p("b")])],
        )],
        vec![p("a"), n("list_item", vec![p("bc")]), p("d")],
        vec![
            n("bullet_list", vec![p("ab"), n("list_item", vec![p("c")])]),
            p("d"),
        ],
        vec![n(
            "blockquote",
            vec![n("list_item", vec![p("ab"), p("c")]), p("d")],
        )],
        vec![n("paragraph", vec![s.text("ab").unwrap(), p("cd")]), p("e")],
        vec![n("list_item", vec![head()]), n("list_item", vec![head()])],
    ];
    for blocks in cases {
        let state = load(&s, blocks.clone());
        let stored = n("doc", blocks);
        assert_eq!(state.doc, stored, "stays as it is");
        edit_everywhere(&state, &shape(&stored));
    }
}

/// #3988: a step looks inside the nodes it inserts, so an app's own transaction
/// cannot bring in what a load would have to clear. It gets the error, and the
/// transaction goes on without the step.
#[test]
fn a_transaction_cannot_insert_a_node_with_forbidden_content_in_it() {
    let s = Rc::new(Schema::starter_kit());
    let bold = vec![Mark::simple(s.mark_type("bold").unwrap().clone())];
    let marked = node(
        &s,
        "code_block",
        vec![s.text_with_marks("b", bold).unwrap()],
    );
    let pictured = node(&s, "code_block", vec![picture(&s, "1")]);
    let quoted = node(&s, "blockquote", vec![marked.clone()]);
    let list = node(&s, "bullet_list", vec![text_in(&s, "paragraph", "p")]);
    let state = editor("ab");
    let schema = state.schema().clone();
    for bad in [marked, pictured, quoted, list] {
        let bad = bad.rebind(&schema).unwrap();
        let content = Fragment::from_node(bad.clone());
        let mut tr = state.tr();
        assert!(tr.replace_with(0, 0, content.clone()).is_err(), "{bad:?}");
        let batch = BatchStep::new(vec![BatchEdit::insert(4, content.clone())]).unwrap();
        assert!(tr.step(Box::new(batch)).is_err(), "{bad:?}");
        let quote = node(&schema, "blockquote", vec![bad.clone()]);
        let around = Slice::new(Fragment::from_node(quote), 0, 0);
        let around = ReplaceAroundStep::new(0, 4, 0, 4, around, 1, true);
        assert!(tr.step(Box::new(around)).is_err(), "{bad:?}");
        assert!(!tr.doc_changed());
        tr.insert_text("X").unwrap();
        assert_eq!(all_text(&state.apply(tr).doc), "Xab");
    }
}

/// The same rule for markup (#3988): a picture in a `<pre>` moves out of the code
/// block as it does on a load, wherever the block is, on a load and on a paste. The
/// text reads as it does with no picture there.
#[test]
fn a_picture_in_a_pre_moves_out_of_the_code_block() {
    let s = Rc::new(Schema::starter_kit());
    let read = |html: &str| {
        let slice = serialize::slice_from_html(&s, html).unwrap();
        let pasted = serialize::slice_from_pasted_html(&s, html).unwrap();
        assert_eq!(pasted, slice, "{html}");
        let doc = s.branch("doc", slice.content).unwrap();
        let state = EditorState::create(s.clone(), doc.clone(), default_plugins());
        assert_eq!(state.doc, doc, "nothing left to clear: {html}");
        shape(&doc)
    };
    let split = r#"code_block("a") paragraph([1]) code_block("b")"#;
    for (html, blocks) in [
        ("<pre>a<img src=1>b</pre>", split.to_string()),
        (
            "<pre><code><b>a</b><i><img src=1></i>b</code></pre>",
            split.to_string(),
        ),
        (
            "<pre><div>a</div><div><img src=1></div><div>b</div></pre>",
            split.to_string(),
        ),
        (
            r#"<div style="white-space: pre"><div>a</div><img src=1><div>b</div></div>"#,
            split.to_string(),
        ),
        ("<pre><img src=1></pre>", "paragraph([1])".to_string()),
        (
            "<ul><li><p>z</p><pre>a<img src=1>b</pre></li></ul>",
            format!(r#"bullet_list(list_item(paragraph("z") {split}))"#),
        ),
        // As before: one text, whatever elements it is in; no picture without a source.
        (
            "<pre><span style='color:red'>fn</span> <b>x</b>()<br>{<div>}</div></pre>",
            r#"code_block("fn x()\n{\n}")"#.to_string(),
        ),
        ("<pre>a<img>b</pre>", r#"code_block("ab")"#.to_string()),
    ] {
        assert_eq!(read(html), format!("doc({blocks})"), "{html}");
    }
    // Its link goes with it, from inside the block and from around it.
    for html in [
        "<pre>a<a href='https://x.io'><img src=1></a></pre>",
        "<a href='https://x.io'><pre>a<img src=1></pre></a>",
    ] {
        let slice = serialize::slice_from_html(&s, html).unwrap();
        assert_eq!(slice.content.child(1).child(0).marks().len(), 1, "{html}");
    }
    // What the editor wrote of an old document reads as that document loads.
    let inside = vec![s.text("a").unwrap(), picture(&s, "1"), s.text("b").unwrap()];
    let old = node(&s, "doc", vec![node(&s, "code_block", inside)]);
    assert_eq!(
        read(&serialize::node_to_html(&old)),
        format!("doc({split})")
    );
}

/// The middle one of three loose items can be lifted: the two left are fewer, though
/// no longer side by side.
#[test]
fn a_loose_item_is_lifted_from_between_two_others() {
    let s = Rc::new(Schema::starter_kit());
    let item = |x: &str| node(&s, "list_item", vec![text_in(&s, "paragraph", x)]);
    let state = load(&s, vec![item("a"), item("b"), item("c")]);
    let mut tr = state.tr();
    tr.set_selection(Selection::cursor(Pos(7)));
    let lifted = state.apply(tr).run("liftListItem").expect("lifts");
    assert_eq!(
        shape(&lifted.doc),
        r#"doc(list_item(paragraph("a")) paragraph("b") list_item(paragraph("c")))"#
    );
    assert_eq!(lifted.run("undo").unwrap().doc, state.doc);
}

/// A split can put right what is wrong further out than its own range (here a document
/// one block short); its undo may bring that back, as one step and in a batch.
#[test]
fn a_split_that_completes_the_document_is_undone() {
    let s = Schema::builder()
        .node(
            "doc",
            NodeSpec::builder("doc")
                .content("paragraph paragraph+")
                .build(),
        )
        .node(
            "paragraph",
            NodeSpec::builder("paragraph").content("text*").build(),
        )
        .node("text", NodeSpec::builder("text").inline().build())
        .build();
    let doc = node(&s, "doc", vec![text_in(&s, "paragraph", "ab")]);
    let empty = || node(&s, "paragraph", Vec::new());
    let halves = Slice::new(Fragment::from_children(vec![empty(), empty()]), 1, 1);
    let one = ReplaceStep::structural(2, 2, halves.clone());
    let batch = BatchStep::new(vec![BatchEdit::Replace {
        from: 2,
        to: 2,
        slice: halves,
    }])
    .unwrap();
    for step in [Box::new(one) as Box<dyn Step>, Box::new(batch)] {
        let split = step.apply(&doc).unwrap();
        assert_eq!(shape(&split), r#"doc(paragraph("a") paragraph("b"))"#);
        assert_eq!(step.invert(&doc).apply(&split).unwrap(), doc);
    }
}
