//! Blocks and atoms: their read and build, the reserved namespace, and the fail-loud cases.

use super::*;

#[test]
fn build_block_rejects_non_textblock_type_inbound() {
    // A22 inbound guard: a peer CRDT carrying a nested block type must NOT be
    // silently materialized.
    let s = schema();
    let bad = BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: "blockquote".into(),
        attrs: Attrs::new(),
        text: "x".into(),
        marks: vec![],
    };
    let err = build_block(&s, &bad).unwrap_err();
    assert!(matches!(err, CollabError::Unsupported(_)), "got {err:?}");

    let unknown = BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: "not_a_real_type".into(),
        attrs: Attrs::new(),
        text: "x".into(),
        marks: vec![],
    };
    assert!(matches!(
        build_block(&s, &unknown).unwrap_err(),
        CollabError::Unsupported(_)
    ));

    // a flat textblock is accepted
    let good = BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: "paragraph".into(),
        attrs: Attrs::new(),
        text: "ok".into(),
        marks: vec![],
    };
    assert!(build_block(&s, &good).is_ok());
}

#[test]
fn the_two_atom_predicates_split_the_starter_kit_between_them() {
    // The pair of predicates that decide what "an atom" means here, pinned against
    // the starter kit. `horizontal_rule` is the block one (a block of its own, with
    // empty text); `image`/`hard_break` are the inline ones (one char inside a
    // block's text). `blockquote`/`table_row` are neither — they hold content — and
    // a textblock is neither, which is what keeps the three paths apart.
    let s = schema();
    let typ = |n: &str| s.node_type(n).expect("starter-kit type").clone();
    assert!(is_leaf_block_atom(&typ("horizontal_rule")));
    assert!(!is_inline_atom(&typ("horizontal_rule")));
    for inline_atom in ["image", "hard_break"] {
        assert!(
            is_inline_atom(&typ(inline_atom)),
            "{inline_atom} is an inline atom and is now in scope"
        );
        assert!(
            !is_leaf_block_atom(&typ(inline_atom)),
            "{inline_atom} is *inline*, so it is not the block kind"
        );
    }
    for container in ["blockquote", "table_row", "task_item", "list_item"] {
        assert!(
            !is_leaf_block_atom(&typ(container)) && !is_inline_atom(&typ(container)),
            "{container} holds content, so it is no kind of atom"
        );
    }
    for textblock in ["paragraph", "heading", "code_block"] {
        assert!(!is_leaf_block_atom(&typ(textblock)) && !is_inline_atom(&typ(textblock)));
        assert!(typ(textblock).is_textblock(), "and is a textblock instead");
    }
    // `text` is inline and a leaf, and is emphatically not an atom: the placeholder
    // stands in for a node that has no text, and text is the thing that has it.
    assert!(!is_inline_atom(&typ("text")));
}

#[test]
fn a_block_atom_reads_and_builds_as_a_block_with_empty_text() {
    // The representation: `read_block`/`build_block` are inverses for an atom, with
    // the empty text standing in for "this node has no content".
    let s = schema();
    let hr = s.branch("horizontal_rule", Fragment::empty()).unwrap();
    let data = read_block(&hr).unwrap();
    assert_eq!(
        data,
        BlockData {
            atom_idents: Vec::new(),
            id: None,
            type_name: "horizontal_rule".into(),
            attrs: Attrs::new(),
            text: String::new(),
            marks: vec![],
        }
    );
    assert_eq!(build_block(&s, &data).unwrap(), hr);
    // And `read_node` admits it at the top level, as the same `Block` shape.
    assert_eq!(read_node(&hr).unwrap(), NodeData::Block(data));
}

#[test]
fn build_block_refuses_an_atom_that_carries_text() {
    // Only a foreign or corrupt writer can produce this — `reconcile_node` replaces
    // a node rather than let a live `Text` survive a retype into an atom — and it is
    // a shape no model can express, so it must fail loud rather than be dropped.
    let s = schema();
    let with_text = BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: "horizontal_rule".into(),
        attrs: Attrs::new(),
        text: "smuggled".into(),
        marks: vec![],
    };
    let err = build_block(&s, &with_text).unwrap_err();
    assert!(matches!(err, CollabError::Unsupported(_)), "got {err:?}");
}

/// `read_block` → `build_block` is an identity for `block`, and the block data it
/// went through, so a test can assert on the wire shape as well as the round trip.
fn round_trip(s: &Schema, block: &Node) -> BlockData {
    let data = read_block(block).expect("read_block");
    assert_eq!(
        &build_block(s, &data).expect("build_block"),
        block,
        "the rebuilt block is the identical model tree"
    );
    data
}

/// An `image` with the starter kit's three attrs.
fn image(s: &Schema, src: &str) -> Node {
    s.create_node(
        "image",
        Attrs::new()
            .with("src", AttrValue::from(src))
            .with("alt", AttrValue::from("a cat"))
            .with("title", AttrValue::from("Cat")),
        Fragment::empty(),
    )
    .unwrap()
}

#[test]
fn an_inline_atom_is_one_placeholder_char_carrying_the_reserved_attribute() {
    // The representation, stated once: the atom occupies exactly one char of the
    // block's text — the same single model position a leaf node has — and its type
    // and attrs ride in an `@atom` span over that char, alongside (not instead of)
    // any real marks.
    let s = schema();
    let para = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![
                s.text("look: ").unwrap(),
                image(&s, "cat.png"),
                s.text(" and on").unwrap(),
            ]),
        )
        .unwrap();
    let data = round_trip(&s, &para);
    assert_eq!(data.text, "look: \u{FFFC} and on");
    assert_eq!(
        data.marks,
        vec![SpanMark {
            name: ATOM_MARK.into(),
            attrs: Attrs::new()
                .with("alt", AttrValue::from("a cat"))
                .with("src", AttrValue::from("cat.png"))
                .with("title", AttrValue::from("Cat"))
                .with(ATOM_TYPE, AttrValue::from("image")),
            start: 6,
            end: 7,
            keyed: false,
        }],
        "one span, over the placeholder char only"
    );
    // And the value survives the *mark* encoding unchanged, which is what lets
    // `read_text_data` read an atom back with no case of its own.
    assert_eq!(
        decode_mark_value(&encode_mark_value(&data.marks[0].attrs)).unwrap(),
        data.marks[0].attrs
    );
}

#[test]
fn a_hard_break_round_trips_at_the_start_middle_and_end_of_a_paragraph() {
    // Shift+Enter is the everyday inline atom, and the three positions are the
    // three ways the run-splitting in `build_block` can be off by one.
    let s = schema();
    let br = || s.branch("hard_break", Fragment::empty()).unwrap();
    for children in [
        vec![br(), s.text("after").unwrap()],
        vec![s.text("a").unwrap(), br(), s.text("b").unwrap()],
        vec![s.text("before").unwrap(), br()],
    ] {
        let para = s
            .branch("paragraph", Fragment::from_children(children))
            .unwrap();
        round_trip(&s, &para);
    }
}

#[test]
fn two_adjacent_atoms_are_two_nodes_even_though_they_coalesce_into_one_span() {
    // Two identical hard breaks are one coalesced `@atom` span over two chars (the
    // canonical span lists coalesce by (name, attrs), and these agree in both) —
    // and they must still rebuild as TWO nodes, which is why `build_block` makes a
    // node per placeholder char and not per span.
    let s = schema();
    let br = || s.branch("hard_break", Fragment::empty()).unwrap();
    let para = s
        .branch("paragraph", Fragment::from_children(vec![br(), br()]))
        .unwrap();
    let data = round_trip(&s, &para);
    assert_eq!(data.text, "\u{FFFC}\u{FFFC}");
    assert_eq!(data.marks.len(), 1, "coalesced into one span: {data:?}");
    assert_eq!((data.marks[0].start, data.marks[0].end), (0, 2));
    assert_eq!(build_block(&s, &data).unwrap().child_count(), 2);
}

#[test]
fn an_atom_inside_a_mark_that_also_covers_the_text_on_both_sides() {
    // The interleaving case: a bold run spanning text-atom-text is ONE bold span
    // over all of it, and the atom breaks the text runs without breaking the mark.
    let s = schema();
    let bold = Mark::simple(s.mark_type("bold").unwrap().clone());
    let para = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![
                s.text_with_marks("a", vec![bold.clone()]).unwrap(),
                image(&s, "cat.png").with_marks(vec![bold.clone()]),
                s.text_with_marks("b", vec![bold]).unwrap(),
            ]),
        )
        .unwrap();
    let data = round_trip(&s, &para);
    let bold_spans: Vec<&SpanMark> = data.marks.iter().filter(|m| m.name == "bold").collect();
    assert_eq!(bold_spans.len(), 1, "one coalesced bold span: {data:?}");
    assert_eq!((bold_spans[0].start, bold_spans[0].end), (0, 3));
}

#[test]
fn an_atom_carries_its_own_mark() {
    // A linked image: the mark is an ordinary span over the atom's char, and the
    // rebuilt node carries it — which is what `Node::with_marks` is for (a
    // non-text node cannot be built through `Schema::text_with_marks`).
    let s = schema();
    let link = Mark::new(
        s.mark_type("link").unwrap().clone(),
        Attrs::new().with("href", AttrValue::from("https://example.test/")),
    );
    let para = s
        .branch(
            "paragraph",
            Fragment::from_node(image(&s, "cat.png").with_marks(vec![link])),
        )
        .unwrap();
    let data = round_trip(&s, &para);
    let names: Vec<&str> = data.marks.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, vec![ATOM_MARK, "link"], "both spans, over one char");
    assert_eq!(
        build_block(&s, &data).unwrap().child(0).marks().len(),
        1,
        "the rebuilt atom keeps its link"
    );
}

#[test]
fn a_literal_placeholder_char_with_no_atom_attribute_is_text() {
    // A user can paste a U+FFFC. Nothing marks it as an atom, so it is a character
    // like any other and must round-trip as one, not vanish and not error.
    let s = schema();
    let para = s
        .branch(
            "paragraph",
            Fragment::from_node(s.text("a\u{FFFC}b").unwrap()),
        )
        .unwrap();
    let data = round_trip(&s, &para);
    assert_eq!(data.text, "a\u{FFFC}b");
    assert!(data.marks.is_empty(), "no atom span: {data:?}");
}

#[test]
fn an_atom_attribute_over_an_ordinary_char_is_ignored_rather_than_fatal() {
    // The one corruption that is NOT fail-loud, and the reason is in
    // `is_atom_char`: an ordinary concurrent edit produces it. yrs swallows an
    // insert at the end boundary of a formatted range into that range, so a peer
    // typing right after an image inherits its `@atom` attribute — and there is no
    // atom node to lose, only a formatting artifact over a char that is already
    // text. Erroring would poison a live session for it.
    let s = schema();
    let stray = BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: "paragraph".into(),
        attrs: Attrs::new(),
        text: "xy".into(),
        marks: vec![SpanMark {
            name: ATOM_MARK.into(),
            attrs: Attrs::new().with(ATOM_TYPE, AttrValue::from("image")),
            start: 0,
            end: 2,
            keyed: false,
        }],
    };
    let built = build_block(&s, &stray).expect("a stray atom attribute is not fatal");
    assert_eq!(built.child_count(), 1);
    assert_eq!(built.child(0).text(), Some("xy"), "still plain text");
}

#[test]
fn a_corrupt_atom_attribute_with_a_real_placeholder_fails_loud() {
    // Where the placeholder IS there, the attribute is the only thing saying what
    // node to build, so every way of it being wrong is a node that would otherwise
    // be silently dropped or silently invented (A22).
    let s = schema();
    let block = |attrs: Attrs| BlockData {
        atom_idents: Vec::new(),
        id: None,
        type_name: "paragraph".into(),
        attrs: Attrs::new(),
        text: "\u{FFFC}".into(),
        marks: vec![SpanMark {
            name: ATOM_MARK.into(),
            attrs,
            start: 0,
            end: 1,
            keyed: false,
        }],
    };
    // A type the schema does not know.
    let err = build_block(&s, &block(Attrs::new().with(ATOM_TYPE, "no_such_node"))).unwrap_err();
    assert!(matches!(err, CollabError::Unsupported(_)), "got {err:?}");
    // A type that is a block, or a textblock, or text — none can stand in a line.
    for not_inline in ["horizontal_rule", "paragraph", "blockquote", "text"] {
        let err = build_block(&s, &block(Attrs::new().with(ATOM_TYPE, not_inline))).unwrap_err();
        assert!(
            matches!(err, CollabError::Unsupported(_)),
            "{not_inline}: got {err:?}"
        );
    }
    // No type at all, or one that is not a string.
    let err = build_block(&s, &block(Attrs::new().with("src", "cat.png"))).unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");
    let err = build_block(&s, &block(Attrs::new().with(ATOM_TYPE, 7i64))).unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");
    // An unknown key in the reserved namespace: a shape a future wire version
    // might mean something by, refused rather than half-read.
    let err = build_block(
        &s,
        &block(Attrs::new().with(ATOM_TYPE, "image").with("@extra", true)),
    )
    .unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");
}

#[test]
fn read_block_refuses_an_inline_atom_carrying_content() {
    // Outbound guard: a node built past its own schema. One char must not stand
    // for content that is really there.
    let s = schema();
    let stuffed = s
        .create_node(
            "image",
            Attrs::new().with("src", AttrValue::from("cat.png")),
            Fragment::from_node(s.text("smuggled").unwrap()),
        )
        .unwrap();
    let para = s.branch("paragraph", Fragment::from_node(stuffed)).unwrap();
    let err = read_block(&para).unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");
}

#[test]
fn read_block_refuses_an_atom_whose_own_attrs_invade_the_reserved_namespace() {
    // The flat `@atom` value works only because `@type` cannot collide with one of
    // the atom's own attrs. An atom that carries a reserved key is refused rather
    // than having it silently overwritten.
    let s = schema();
    let odd = s
        .create_node(
            "image",
            Attrs::new()
                .with("src", AttrValue::from("cat.png"))
                .with(ATOM_TYPE, AttrValue::from("hard_break")),
            Fragment::empty(),
        )
        .unwrap();
    let para = s.branch("paragraph", Fragment::from_node(odd)).unwrap();
    let err = read_block(&para).unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");
}

#[test]
fn a_schema_mark_in_the_reserved_namespace_fails_loud() {
    // The other half of the same guarantee, from the schema's side: a mark type
    // named `@atom` would make a mark and an atom indistinguishable on the wire, in
    // both directions, so the projection refuses to read into such a schema at all.
    let mut builder = rinch_editor_core::SchemaBuilder::new();
    builder = builder.node(
        "doc",
        rinch_editor_core::NodeSpec::builder("doc")
            .content("block+")
            .build(),
    );
    builder = builder.node(
        "paragraph",
        rinch_editor_core::NodeSpec::builder("paragraph")
            .content("inline*")
            .group("block")
            .build(),
    );
    builder = builder.node(
        "text",
        rinch_editor_core::NodeSpec::builder("text")
            .group("inline")
            .inline()
            .build(),
    );
    builder = builder.mark(ATOM_MARK, rinch_editor_core::MarkSpec::simple(ATOM_MARK));
    let hostile = builder.build();
    let err = build_block(
        &hostile,
        &BlockData {
            atom_idents: Vec::new(),
            id: None,
            type_name: "paragraph".into(),
            attrs: Attrs::new(),
            text: "hi".into(),
            marks: vec![],
        },
    )
    .unwrap_err();
    assert!(matches!(err, CollabError::Schema(_)), "got {err:?}");
}

#[test]
fn an_inline_atom_is_still_not_a_block_on_its_own() {
    // The one boundary this does NOT move: an `image` is in scope *inside* a
    // textblock's text, never as a top-level node of its own.
    let s = schema();
    let err = read_node(&image(&s, "cat.png")).unwrap_err();
    assert!(matches!(err, CollabError::Unsupported(_)), "got {err:?}");
}

#[test]
fn to_doc_fails_loud_on_a_non_flat_block_in_the_crdt() {
    // End-to-end inbound path: hand-corrupt a block's type in the CRDT and confirm
    // `to_doc` errors rather than producing a non-flat node.
    let s = schema();
    let para = s
        .branch("paragraph", Fragment::from_node(s.text("hi").unwrap()))
        .unwrap();
    let doc = s.branch("doc", Fragment::from_node(para)).unwrap();
    let cdoc = CollabDoc::from_doc(&doc).unwrap();
    {
        let mut txn = cdoc.doc.transact_mut();
        let block = child_map(&txn, &cdoc.content, 0).unwrap();
        block.insert(&mut txn, TYPE, Any::String("blockquote".into()));
    }
    assert!(matches!(
        cdoc.to_doc(&s).unwrap_err(),
        CollabError::Unsupported(_)
    ));
}
