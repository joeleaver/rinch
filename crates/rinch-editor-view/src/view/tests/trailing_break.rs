//! The trailing-break placeholder (#1172).

use super::*;

// ── The trailing-break placeholder (#1172) ─────────────────────────────

fn hard_break(s: &Schema) -> Node {
    s.create_node(
        "hard_break",
        rinch_editor_core::Attrs::new(),
        Fragment::empty(),
    )
    .unwrap()
}

fn para_of(s: &Schema, kids: Vec<Node>) -> Node {
    s.branch("paragraph", Fragment::from_children(kids))
        .unwrap()
}

/// `(tag, data-pm-type, is the placeholder)` for each child of `id`.
fn shape(h: &Harness, id: NodeId) -> Vec<(String, Option<String>, bool)> {
    children(h, id)
        .into_iter()
        .map(|c| {
            let d = h.doc.borrow();
            (
                d.tag_name(c).unwrap_or_else(|| "#text".into()),
                d.get_attribute(c, "data-pm-type"),
                d.get_attribute(c, TRAILING_BREAK_ATTR).is_some(),
            )
        })
        .collect()
}

fn placeholders(h: &Harness, id: NodeId) -> usize {
    shape(h, id).iter().filter(|c| c.2).count()
}

fn is_last_child_placeholder(h: &Harness, id: NodeId) -> bool {
    shape(h, id).last().is_some_and(|c| c.2)
}

/// A paragraph ending in a hard break gets a second, unmodelled `<br>`
/// after it; one with anything after its break does not.
#[test]
fn a_trailing_hard_break_gets_a_placeholder_after_it() {
    let h = harness();
    let s = schema();
    let st = state(
        s.clone(),
        doc_node(
            &s,
            vec![
                para_of(&s, vec![s.text("ab").unwrap(), hard_break(&s)]),
                para_of(
                    &s,
                    vec![s.text("ab").unwrap(), hard_break(&s), s.text("cd").unwrap()],
                ),
                para_of(&s, vec![hard_break(&s)]),
            ],
        ),
    );
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let blocks = children(&h, h.container_id);
    let br = |ph: bool| {
        (
            "br".to_string(),
            (!ph).then(|| "hard_break".to_string()),
            ph,
        )
    };
    let t = ("#text".to_string(), None, false);
    assert_eq!(shape(&h, blocks[0]), vec![t.clone(), br(false), br(true)]);
    assert_eq!(shape(&h, blocks[1]), vec![t.clone(), br(false), t.clone()]);
    assert_eq!(shape(&h, blocks[2]), vec![br(false), br(true)]);
}

/// Every edit that makes or unmakes a trailing break shows or drops the
/// placeholder, which is always the last child; a dropped one is
/// discarded (#719), not merely removed.
#[test]
fn the_placeholder_follows_edits_and_stays_last() {
    let h = harness();
    let s = schema();
    let mut st = state(s.clone(), doc_node(&s, vec![para(&s, "ab")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let p = children(&h, h.container_id)[0];
    assert_eq!(placeholders(&h, p), 0, "no break, no placeholder");

    let mut step = |st: &mut EditorState, f: &dyn Fn(&mut rinch_editor_core::Transaction)| {
        let mut tr = st.tr();
        f(&mut tr);
        let next = st.apply(tr);
        view.update_dom(st, &next);
        *st = next;
    };

    // Shift+Enter at the end: a trailing break.
    step(&mut st, &|tr| {
        tr.set_selection(Selection::cursor(rinch_editor_core::Pos(3)));
        tr.replace_selection_with(hard_break(&s)).unwrap();
    });
    assert_eq!(placeholders(&h, p), 1);
    assert!(is_last_child_placeholder(&h, p));
    let first = *children(&h, p).last().unwrap();

    // Typing before the break keeps it trailing: the same placeholder.
    step(&mut st, &|tr| {
        tr.set_selection(Selection::cursor(rinch_editor_core::Pos(3)));
        tr.insert_text("X").unwrap();
    });
    assert_eq!(placeholders(&h, p), 1);
    assert_eq!(*children(&h, p).last().unwrap(), first, "kept, not rebuilt");

    // A second break at the end: still one placeholder, still last — the
    // new break goes in before it.
    step(&mut st, &|tr| {
        tr.set_selection(Selection::cursor(rinch_editor_core::Pos(5)));
        tr.replace_selection_with(hard_break(&s)).unwrap();
    });
    assert_eq!(placeholders(&h, p), 1);
    assert!(is_last_child_placeholder(&h, p));
    assert_eq!(children(&h, p).len(), 4, "abX, br, br, placeholder");

    // Typing after the last break: it is no longer trailing.
    step(&mut st, &|tr| {
        tr.set_selection(Selection::cursor(rinch_editor_core::Pos(6)));
        tr.insert_text("y").unwrap();
    });
    assert_eq!(placeholders(&h, p), 0);
    assert_eq!(
        tag(&h, NodeId(first.0)),
        None,
        "#719: the dropped placeholder is discarded"
    );

    // Deleting the text after it makes it trailing again.
    step(&mut st, &|tr| {
        tr.delete(6, 7).unwrap();
    });
    assert_eq!(placeholders(&h, p), 1);
    assert!(is_last_child_placeholder(&h, p));

    // Deleting the trailing break: the block ends in a break still (the
    // first one), so one placeholder, last.
    step(&mut st, &|tr| {
        tr.delete(5, 6).unwrap();
    });
    assert_eq!(placeholders(&h, p), 1);
    assert!(is_last_child_placeholder(&h, p));
    // And the last break: none.
    step(&mut st, &|tr| {
        tr.delete(4, 5).unwrap();
    });
    assert_eq!(placeholders(&h, p), 0);
    assert_eq!(text(&h, p).as_deref(), Some("abX"));
}

/// A marked hard break is wrapped in its mark; the placeholder is the
/// block's own child, after the wrapper.
#[test]
fn a_marked_trailing_break_puts_the_placeholder_after_its_wrapper() {
    let h = harness();
    let s = schema();
    let bold = mk(&s, "bold", Default::default());
    let br = s
        .create_node(
            "hard_break",
            rinch_editor_core::Attrs::new(),
            Fragment::empty(),
        )
        .unwrap()
        .with_marks(vec![bold.clone()]);
    let st = state(
        s.clone(),
        doc_node(
            &s,
            vec![para_of(
                &s,
                vec![s.text_with_marks("ab", vec![bold]).unwrap(), br],
            )],
        ),
    );
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let p = children(&h, h.container_id)[0];
    assert!(is_last_child_placeholder(&h, p), "{:?}", shape(&h, p));
    assert_eq!(placeholders(&h, p), 1);
}

/// A code block whose text ends in a newline gets the placeholder too
/// (ProseMirror's rule), after the text; text that stops ending in one
/// drops it.
#[test]
fn a_code_block_ending_in_a_newline_gets_a_placeholder() {
    let h = harness();
    let s = schema();
    let code = |t: &str| {
        s.branch("code_block", Fragment::from_node(s.text(t).unwrap()))
            .unwrap()
    };
    let mut st = state(s.clone(), doc_node(&s, vec![code("ab\n"), code("cd")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let blocks = children(&h, h.container_id);
    assert_eq!(placeholders(&h, blocks[0]), 1);
    assert!(is_last_child_placeholder(&h, blocks[0]));
    assert_eq!(placeholders(&h, blocks[1]), 0, "no final newline");
    // Typing after the newline patches the text in place; it no longer
    // ends in one.
    let mut tr = st.tr();
    tr.set_selection(Selection::cursor(rinch_editor_core::Pos(4)));
    tr.insert_text("x").unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    st = next;
    assert_eq!(placeholders(&h, blocks[0]), 0);
    // And a newline at the end of the second block's text.
    let mut tr = st.tr();
    tr.set_selection(Selection::cursor(rinch_editor_core::Pos(9)));
    tr.insert_text("\n").unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);
    assert_eq!(placeholders(&h, blocks[1]), 1, "{:?}", shape(&h, blocks[1]));
    assert!(is_last_child_placeholder(&h, blocks[1]));
}
