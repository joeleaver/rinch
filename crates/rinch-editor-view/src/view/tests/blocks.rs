//! Splits, joins, restructuring and the empty-editor placeholder keep the right hosts.

use super::*;

/// The text of each block the container holds, in order (overlays have
/// no `data-pm-type` and are skipped).
fn block_texts(h: &Harness) -> Vec<(NodeId, String)> {
    children(h, h.container_id)
        .into_iter()
        .filter(|&id| pm_type(h, id).is_some())
        .map(|id| (id, text(h, id).unwrap_or_default()))
        .collect()
}

/// The host element currently showing `t`.
fn host_of(h: &Harness, t: &str) -> NodeId {
    block_texts(h)
        .into_iter()
        .find(|(_, s)| s == t)
        .unwrap_or_else(|| panic!("no block shows {t:?}"))
        .0
}

/// Splitting a block in the **middle** of the document keeps every block
/// after it on its own host node (issue #905).
///
/// The diff used to be purely positional, so inserting one block shifted
/// every later model block onto its predecessor's host: each one's text
/// was rewritten (`set_text`) and every paragraph below the caret was
/// re-shaped on the desktop — 31 shapes for one Enter in 30 paragraphs.
/// Matching the unchanged (`same_ref`) prefix and suffix first leaves them
/// alone. Off the fixed point: the split is neither the first nor the last
/// block, and two blocks follow it, so a positional diff moves both.
#[test]
fn a_split_in_the_middle_keeps_the_blocks_after_it_on_their_hosts() {
    let h = harness();
    let s = schema();
    let mut st = state(
        s.clone(),
        doc_node(
            &s,
            vec![para(&s, "a"), para(&s, "bc"), para(&s, "d"), para(&s, "e")],
        ),
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let (a, bc, d, e) = (
        host_of(&h, "a"),
        host_of(&h, "bc"),
        host_of(&h, "d"),
        host_of(&h, "e"),
    );
    let (d_text, e_text) = (children(&h, d)[0], children(&h, e)[0]);

    // 0[p 1 a 2]3[p 4 b 5 c 6]7 — split between "b" and "c".
    st.selection = Selection::cursor(rinch_editor_core::Pos(5));
    let next = st.run("splitBlock").expect("split applies");
    view.update_dom(&st, &next);

    let after: Vec<String> = block_texts(&h).into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        after,
        ["a", "b", "c", "d", "e"],
        "the host reads as the model"
    );
    assert_eq!(host_of(&h, "a"), a, "the block before is untouched");
    assert_eq!(host_of(&h, "b"), bc, "the split block is patched in place");
    assert_eq!(host_of(&h, "d"), d, "#905: `d` stays on its own host");
    assert_eq!(host_of(&h, "e"), e, "#905: `e` stays on its own host");
    assert_eq!(children(&h, d)[0], d_text, "and on its own text node");
    assert_eq!(children(&h, e)[0], e_text, "and on its own text node");
}

/// Joining two blocks in the middle of the document keeps the blocks after
/// the join on their hosts, and discards the joined-away block's host — not
/// the last one (issue #905).
#[test]
fn a_join_in_the_middle_discards_the_joined_block_not_the_last() {
    let h = harness();
    let s = schema();
    let mut st = state(
        s.clone(),
        doc_node(
            &s,
            vec![
                para(&s, "a"),
                para(&s, "b"),
                para(&s, "c"),
                para(&s, "d"),
                para(&s, "e"),
            ],
        ),
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let (b, c, d, e) = (
        host_of(&h, "b"),
        host_of(&h, "c"),
        host_of(&h, "d"),
        host_of(&h, "e"),
    );

    // 0[p1 a 2]3[p4 b 5]6[p7 c 8]9 — Backspace at the start of "c".
    st.selection = Selection::cursor(rinch_editor_core::Pos(7));
    let next = st.run("deleteCharBackward").expect("join applies");
    view.update_dom(&st, &next);

    let after: Vec<String> = block_texts(&h).into_iter().map(|(_, t)| t).collect();
    assert_eq!(after, ["a", "bc", "d", "e"], "the host reads as the model");
    assert_eq!(host_of(&h, "bc"), b, "the joined block is patched in place");
    assert_eq!(host_of(&h, "d"), d, "#905: `d` stays on its own host");
    assert_eq!(host_of(&h, "e"), e, "#905: `e` stays on its own host");
    assert_eq!(tag(&h, c), None, "#719: the joined-away block is discarded");
}

/// Whatever the edit, the host's blocks read as the model's, in order —
/// inserted and removed at the start, the middle and the end, several at
/// once, and with a changed block between two unchanged ones.
#[test]
fn the_host_reads_as_the_model_after_inserts_and_removals_anywhere() {
    let s = schema();
    let texts = |v: &[&str]| -> Node { doc_node(&s, v.iter().map(|t| para(&s, t)).collect()) };
    let cases: &[(&[&str], &[&str])] = &[
        (&["a", "b", "c"], &["x", "a", "b", "c"]),
        (&["a", "b", "c"], &["a", "b", "c", "x"]),
        (&["a", "b", "c"], &["a", "x", "y", "b", "c"]),
        (&["a", "b", "c", "d"], &["a", "d"]),
        (&["a", "b", "c", "d"], &["b", "c", "d"]),
        (&["a", "b", "c", "d"], &["a", "b", "c"]),
        (&["a", "b", "c"], &["a", "x", "c"]),
        (&["a", "b", "c"], &["a", "x", "y", "z", "c"]),
        (&["a", "b", "c", "d"], &["a", "x", "d"]),
        (&["a"], &["x", "y"]),
    ];
    for (before, after) in cases {
        let h = harness();
        let old = texts(before);
        let st = state(s.clone(), old.clone());
        let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
        // Keep the unchanged blocks as the SAME `Rc`s, as a real
        // transaction does, so the diff can match them.
        let blocks: Vec<Node> = after
            .iter()
            .map(|t| {
                (0..old.child_count())
                    .map(|i| old.child(i))
                    .find(|c| c.child(0).text() == Some(*t))
                    .cloned()
                    .unwrap_or_else(|| para(&s, t))
            })
            .collect();
        let mut next = st.clone();
        next.doc = doc_node(&s, blocks);
        view.update_dom(&st, &next);
        let got: Vec<String> = block_texts(&h).into_iter().map(|(_, t)| t).collect();
        assert_eq!(&got, after, "{before:?} -> {after:?}");
    }
}

/// A run inserted in front of an unchanged **mark-wrapped** run goes in
/// before the run's outermost wrapper, not inside it (issue #905's review).
///
/// For a bold run the `<strong>` is a wrapper the textblock places, while
/// its `dom` is the text node inside it. Inserting before `dom` would put
/// the plain text inside the `<strong>`; `regroup_inline` places each run
/// by its own marks (#1833). No block-level fixture can tell the two apart.
#[test]
fn a_run_typed_in_front_of_a_bold_run_lands_outside_its_wrapper() {
    let h = harness();
    let s = schema();
    let bold = mk(&s, "bold", rinch_editor_core::Attrs::default());
    let old = doc_node(&s, vec![marked_para(&s, "b", vec![bold])]);
    let st = state(s.clone(), old.clone());
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let p = children(&h, h.container_id)[0];
    let strong = children(&h, p)[0];
    assert_eq!(tag(&h, strong).as_deref(), Some("strong"), "precondition");

    // The same bold run (`same_ref`), with a plain run in front of it.
    let bold_run = old.child(0).child(0).clone();
    let para = s
        .branch(
            "paragraph",
            Fragment::from_children(vec![s.text("a").unwrap(), bold_run]),
        )
        .unwrap();
    let mut next = st.clone();
    next.doc = doc_node(&s, vec![para]);
    view.update_dom(&st, &next);

    let kids = children(&h, p);
    assert_eq!(kids.len(), 2, "a plain run and the bold run: {kids:?}");
    assert_eq!(tag(&h, kids[0]), None, "the new run is a bare text node");
    assert_eq!(text(&h, kids[0]).as_deref(), Some("a"));
    assert_eq!(kids[1], strong, "the bold run keeps its wrapper");
    assert_eq!(
        text(&h, strong).as_deref(),
        Some("b"),
        "and nothing joins it"
    );
}

#[test]
fn wrap_in_blockquote_restructures_host() {
    let h = harness();
    let s = schema();
    let st = state(s.clone(), doc_node(&s, vec![para(&s, "quote me")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let next = st.run("wrapInBlockquote").expect("wrap applies");
    view.update_dom(&st, &next);

    let blocks = children(&h, h.container_id);
    assert_eq!(blocks.len(), 1);
    assert_eq!(tag(&h, blocks[0]).as_deref(), Some("blockquote"));
    let inner = children(&h, blocks[0]);
    assert_eq!(tag(&h, inner[0]).as_deref(), Some("p"));
    assert_eq!(text(&h, blocks[0]).as_deref(), Some("quote me"));
}

#[test]
fn unchanged_sibling_is_not_rebuilt() {
    // Editing the 2nd paragraph must not touch the 1st paragraph's host node
    // (the `same_ref` fast skip, A12).
    let h = harness();
    let s = schema();
    let st = state(
        s.clone(),
        doc_node(&s, vec![para(&s, "keep"), para(&s, "edit")]),
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let first_before = children(&h, h.container_id)[0];
    let first_text_before = children(&h, first_before)[0];

    // Type into the second paragraph (positions: 0[p 1 keep 5]6[p 7 edit 11]12).
    let mut tr = st.tr();
    tr.set_selection(Selection::cursor(rinch_editor_core::Pos(11)));
    tr.insert_text("!").unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);

    let first_after = children(&h, h.container_id)[0];
    let first_text_after = children(&h, first_after)[0];
    assert_eq!(first_before, first_after, "1st paragraph element untouched");
    assert_eq!(
        first_text_before, first_text_after,
        "1st paragraph text node untouched"
    );
    assert_eq!(
        text(&h, children(&h, h.container_id)[1]).as_deref(),
        Some("edit!")
    );
}

#[test]
fn placeholder_shows_for_empty_doc_and_hides_after_typing() {
    let h = harness();
    let s = schema();
    let empty = doc_node(&s, vec![s.branch("paragraph", Fragment::empty()).unwrap()]);
    let st = EditorState::create(
        s.clone(),
        empty,
        vec![Rc::new(PlaceholderPlugin::new("Write something…"))],
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    // The placeholder overlay exists.
    let has_placeholder = |h: &Harness| {
        children(h, h.container_id).iter().any(|&id| {
            h.doc
                .borrow()
                .get_attribute(id, "data-pm-placeholder")
                .is_some()
        })
    };
    assert!(has_placeholder(&h), "placeholder shown while empty");

    // Type a character — the doc is no longer empty, placeholder disappears.
    let mut tr = st.tr();
    tr.set_selection(Selection::cursor(rinch_editor_core::Pos(1)));
    tr.insert_text("x").unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    assert!(
        !has_placeholder(&h),
        "placeholder removed once content exists"
    );
}

/// The placeholder is **discarded** when it goes away, not merely removed
/// (issue #719): `self.placeholder.take()` drops the handle in the same
/// breath, and a fresh one is built the next time the doc goes empty.
#[test]
fn a_dismissed_placeholder_is_discarded() {
    let h = harness();
    let s = schema();
    let empty = doc_node(&s, vec![s.branch("paragraph", Fragment::empty()).unwrap()]);
    let st = EditorState::create(
        s.clone(),
        empty,
        vec![Rc::new(PlaceholderPlugin::new("Write something…"))],
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let placeholder = *children(&h, h.container_id)
        .iter()
        .find(|&&id| {
            h.doc
                .borrow()
                .get_attribute(id, "data-pm-placeholder")
                .is_some()
        })
        .expect("precondition: the placeholder is mounted");

    let mut tr = st.tr();
    tr.set_selection(Selection::cursor(rinch_editor_core::Pos(1)));
    tr.insert_text("x").unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);

    assert_eq!(
        tag(&h, placeholder),
        None,
        "#719: the dismissed placeholder must be discarded, so the backend can release it"
    );
}
