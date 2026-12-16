//! Mark wrappers, and the host a node selection of a leaf resolves to.

use super::*;

// ── inline mark wrappers (M5.5a) ─────────────────────────────────────────

#[test]
fn bold_run_wraps_text_in_strong() {
    let h = harness();
    let s = schema();
    let doc = doc_node(
        &s,
        vec![marked_para(
            &s,
            "hi",
            vec![mk(&s, "bold", Default::default())],
        )],
    );
    let st = state(s.clone(), doc);
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p = children(&h, h.container_id)[0];
    let strong = children(&h, p)[0];
    assert_eq!(tag(&h, strong).as_deref(), Some("strong"));
    assert_eq!(attr_of(&h, strong, "data-pm-mark").as_deref(), Some("bold"));
    assert_eq!(text(&h, strong).as_deref(), Some("hi"));
}

#[test]
fn nested_marks_nest_wrappers_innermost_first() {
    // marks = [bold, italic] → bold innermost, italic outermost (matches
    // copy-out HTML `<em><strong>x</strong></em>`).
    let h = harness();
    let s = schema();
    let marks = vec![
        mk(&s, "bold", Default::default()),
        mk(&s, "italic", Default::default()),
    ];
    let st = state(s.clone(), doc_node(&s, vec![marked_para(&s, "x", marks)]));
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p = children(&h, h.container_id)[0];
    let outer = children(&h, p)[0];
    assert_eq!(tag(&h, outer).as_deref(), Some("em"), "italic is outermost");
    let inner = children(&h, outer)[0];
    assert_eq!(
        tag(&h, inner).as_deref(),
        Some("strong"),
        "bold is innermost"
    );
    assert_eq!(text(&h, inner).as_deref(), Some("x"));
}

#[test]
fn list_items_with_combined_marks_project_wrappers() {
    // bullet_list(li(p[bold "a"]), li(p[italic "b"]), li(p[bold+italic "c"]))
    // → <ul><li><p><strong>a</strong></p>…<li><p><em><strong>c</strong></em>…
    let h = harness();
    let s = schema();
    let li = |t: &str, marks: Vec<Mark>| {
        s.branch("list_item", Fragment::from_node(marked_para(&s, t, marks)))
            .unwrap()
    };
    let list = s
        .branch(
            "bullet_list",
            Fragment::from_children(vec![
                li("a", vec![mk(&s, "bold", Default::default())]),
                li("b", vec![mk(&s, "italic", Default::default())]),
                li(
                    "c",
                    vec![
                        mk(&s, "bold", Default::default()),
                        mk(&s, "italic", Default::default()),
                    ],
                ),
            ]),
        )
        .unwrap();
    let st = state(s.clone(), doc_node(&s, vec![list]));
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let ul = children(&h, h.container_id)[0];
    assert_eq!(tag(&h, ul).as_deref(), Some("ul"));
    let items = children(&h, ul);
    assert_eq!(items.len(), 3, "three list items");

    // The first inline child of an item's <p> (its outermost mark wrapper).
    let item_wrapper = |idx: usize| {
        let p = children(&h, items[idx])[0];
        assert_eq!(
            tag(&h, p).as_deref(),
            Some("p"),
            "list item holds a paragraph"
        );
        children(&h, p)[0]
    };

    let bold = item_wrapper(0);
    assert_eq!(tag(&h, bold).as_deref(), Some("strong"));
    assert_eq!(text(&h, bold).as_deref(), Some("a"));

    let ital = item_wrapper(1);
    assert_eq!(tag(&h, ital).as_deref(), Some("em"));
    assert_eq!(text(&h, ital).as_deref(), Some("b"));

    let outer = item_wrapper(2);
    assert_eq!(tag(&h, outer).as_deref(), Some("em"), "italic outermost");
    let inner = children(&h, outer)[0];
    assert_eq!(tag(&h, inner).as_deref(), Some("strong"), "bold innermost");
    assert_eq!(text(&h, inner).as_deref(), Some("c"));
}

#[test]
fn link_mark_sets_href_on_anchor() {
    let h = harness();
    let s = schema();
    let href = rinch_editor_core::Attrs::from_iter([(
        "href",
        rinch_editor_core::AttrValue::from("https://example.test"),
    )]);
    let st = state(
        s.clone(),
        doc_node(
            &s,
            vec![marked_para(&s, "click", vec![mk(&s, "link", href)])],
        ),
    );
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p = children(&h, h.container_id)[0];
    let a = children(&h, p)[0];
    assert_eq!(tag(&h, a).as_deref(), Some("a"));
    assert_eq!(
        attr_of(&h, a, "href").as_deref(),
        Some("https://example.test")
    );
    assert_eq!(text(&h, a).as_deref(), Some("click"));
}

#[test]
fn toggling_bold_over_a_range_rebuilds_the_run_with_a_wrapper() {
    // A mark-set change can't be patched in place — the run rebuilds, wrapping
    // the text in <strong>.
    let h = harness();
    let mut st = state(schema(), doc_node(&schema(), vec![para(&schema(), "abcd")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p = children(&h, h.container_id)[0];
    assert_eq!(
        tag(&h, children(&h, p)[0]),
        None,
        "plain text node, no wrapper"
    );

    // Select the whole word and bold it.
    st.selection = Selection::text(rinch_editor_core::Pos(1), rinch_editor_core::Pos(5));
    let next = st.run("toggleBold").expect("toggleBold applies");
    view.update_dom(&st, &next);

    let p_after = children(&h, h.container_id)[0];
    let child = children(&h, p_after)[0];
    assert_eq!(
        tag(&h, child).as_deref(),
        Some("strong"),
        "run now wrapped in <strong>"
    );
    assert_eq!(text(&h, child).as_deref(), Some("abcd"));
}

// ── node-views: NodeSelection of a leaf (image / horizontal rule) ─────────

#[test]
fn node_selection_host_round_trips_for_block_atom() {
    let h = harness();
    let s = schema();
    let hr = s.branch("horizontal_rule", Fragment::empty()).unwrap();
    let st = state(s.clone(), doc_node(&s, vec![para(&s, "ab"), hr]));
    let view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    // The hr is the 2nd container child; it renders as <hr>.
    let blocks = children(&h, h.container_id);
    assert_eq!(blocks.len(), 2);
    assert_eq!(tag(&h, blocks[1]).as_deref(), Some("hr"));
    let hr_id = blocks[1].0;

    // Forward: the position just before the hr (model pos 4) → the hr host id.
    assert_eq!(
        view.node_host_at(&st.doc, rinch_editor_core::Pos(4)),
        Some(hr_id)
    );
    // Inverse: the hr host id → (pos-before, node).
    let (pos, node) = view.node_pos_for_host(hr_id).expect("hr is a placed node");
    assert_eq!(pos, 4, "position immediately before the hr");
    assert_eq!(node.type_name(), "horizontal_rule");

    // A textblock host is not a node-selectable leaf.
    assert!(view.node_pos_for_host(blocks[0].0).is_some()); // the paragraph IS a node…
    // …but its position-before is 0 and it isn't a leaf — selectability is the
    // core's call (`Selection::node_at`), exercised in the handle tests.
}

#[test]
fn marked_inline_leaf_node_host_is_the_inner_element() {
    // A node selection of a *marked* inline leaf (a linked image) must outline
    // the inner <img>, not the <a> mark wrapper — so node_host_at returns the
    // img host id (the inner `dom`), not the `<a>` wrapper id.
    let h = harness();
    let s = schema();
    let slice = rinch_editor_core::serialize::slice_from_html(
        &s,
        "<p>a<a href=\"https://example.com\"><img src=\"y.png\"></a></p>",
    )
    .expect("parse linked image");
    let st = state(s.clone(), s.branch("doc", slice.content).unwrap());
    let view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    // Host tree: the paragraph's children are the text "a" and the <a> mark
    // wrapper, whose only child is the <img>. (Also asserts the fixture really
    // wraps the image — i.e. the parser applied the link mark to the leaf.)
    let para = children(&h, h.container_id)[0];
    let a_id = *children(&h, para)
        .iter()
        .find(|&&c| tag(&h, c).as_deref() == Some("a"))
        .expect("the image is wrapped in an <a> mark wrapper");
    let img_id = children(&h, a_id)[0];
    assert_eq!(tag(&h, img_id).as_deref(), Some("img"));

    // doc(p(text "a", image)) → positions 0[p 1 a 2 (img) 3]4 ; the image is at 2.
    let host = view.node_host_at(&st.doc, rinch_editor_core::Pos(2));
    assert_eq!(host, Some(img_id.0), "outline traces the inner <img>");
    assert_ne!(host, Some(a_id.0), "not the <a> mark wrapper");
}
