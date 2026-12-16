//! Scroll-into-view requests follow the selection overlay only when it moves.

use super::*;

// ── ScrollSelectionIntoView: emitted only when the selection actually moved ──

/// `doc(p(), p())` mounted into `h`, with both paragraphs given stacked 200x20
/// boxes. Two empty paragraphs because
/// [`empty_block_caret`](RinchDomEditorView::empty_block_caret) is the one caret
/// path the mock can drive — it has no text layout, so `query_caret_position`
/// always declines — and stacked because a cursor in the first vs. the second is
/// then a genuine caret *move*.
fn measured_empty_paragraphs(h: &Harness, s: &Rc<Schema>) -> (EditorState, RinchDomEditorView) {
    let empty = || s.branch("paragraph", Fragment::empty()).unwrap();
    let st = state(s.clone(), doc_node(s, vec![empty(), empty()]));
    let view = RinchDomEditorView::new(h.container.clone(), doc_ref(h), &st);
    let blocks = children(h, h.container_id);
    let mut m = h.mock.borrow_mut();
    for (i, b) in blocks.iter().enumerate() {
        m.__set_node_layout(*b, 0.0, i as f32 * 20.0, 200.0, 20.0);
    }
    (st, view)
}

fn cursor_at(st: &mut EditorState, pos: usize) {
    st.selection = Selection::cursor(rinch_editor_core::Pos(pos));
}

/// The attribute marking which overlay div a handle points at.
fn overlay_kind(h: &Harness, node: &NodeHandle) -> Option<String> {
    let d = h.doc.borrow();
    ["data-pm-caret", "data-pm-selected", "data-pm-selection"]
        .into_iter()
        .find(|a| d.get_attribute(node.node_id(), a).is_some())
        .map(str::to_string)
}

#[test]
fn caret_placement_and_moves_request_a_scroll_into_view() {
    let h = harness();
    let s = schema();
    let (mut st, mut view) = measured_empty_paragraphs(&h, &s);

    // doc(p(), p()) → 0[p 1]2[p 3]4.
    cursor_at(&mut st, 1);
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView],
        "the caret's first placement is a move — bring it into view"
    );
    assert!(view.last_caret.is_some(), "a caret was placed");

    cursor_at(&mut st, 3);
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView],
        "a caret that moved to another block is brought into view"
    );
}

#[test]
fn a_repeat_caret_pass_on_an_unchanged_selection_requests_no_scroll() {
    let h = harness();
    let s = schema();
    let (mut st, mut view) = measured_empty_paragraphs(&h, &s);

    cursor_at(&mut st, 1);
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView]
    );

    // `update_all_carets` sweeps every mounted editor on every layout pass, so
    // this runs constantly with nothing changed. Scrolling here would yank a
    // user who has wheel-scrolled away from the caret straight back to it.
    assert_eq!(
        view.update_caret(&st),
        Vec::new(),
        "an unchanged caret must not re-request a scroll"
    );
    assert_eq!(view.update_caret(&st), Vec::new());
}

#[test]
fn a_blink_toggle_requests_no_scroll() {
    let h = harness();
    let s = schema();
    let (mut st, mut view) = measured_empty_paragraphs(&h, &s);

    cursor_at(&mut st, 1);
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView]
    );

    // The blink driver never goes through `update_caret` at all, and a caret
    // pass landing between the two phases finds the same geometry — so neither
    // half of a blink scrolls anything.
    assert_eq!(view.set_caret_blink_visible(false), Some(true));
    assert_eq!(
        view.update_caret(&st),
        Vec::new(),
        "a caret in its hidden blink phase is still in the same place"
    );
    assert_eq!(view.set_caret_blink_visible(true), Some(true));
    assert_eq!(view.update_caret(&st), Vec::new());
}

#[test]
fn a_caret_that_cannot_be_placed_requests_no_scroll() {
    let h = harness();
    let s = schema();
    // The same document, *unmeasured*: the mock reports no box for either
    // paragraph, so there is no caret geometry to scroll to.
    let empty = || s.branch("paragraph", Fragment::empty()).unwrap();
    let mut st = state(s.clone(), doc_node(&s, vec![empty(), empty()]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    cursor_at(&mut st, 1);
    assert_eq!(view.update_caret(&st), Vec::new());
    assert!(view.last_caret.is_none(), "no caret was placed");
    assert!(
        view.scroll_anchor().is_none(),
        "and so there is nothing to anchor a scroll to"
    );
}

#[test]
fn the_caret_arms_scroll_anchor_is_the_caret_element() {
    let h = harness();
    let s = schema();
    let (mut st, mut view) = measured_empty_paragraphs(&h, &s);

    cursor_at(&mut st, 1);
    view.update_caret(&st);

    let anchor = view.scroll_anchor().expect("a caret to scroll to");
    assert_eq!(
        overlay_kind(&h, anchor).as_deref(),
        Some("data-pm-caret"),
        "the view points the runtime at the caret bar itself"
    );
}

#[test]
fn a_node_selection_requests_a_scroll_once_per_move() {
    let h = harness();
    let s = schema();
    let hr = || s.branch("horizontal_rule", Fragment::empty()).unwrap();
    let mut st = state(s.clone(), doc_node(&s, vec![hr(), hr()]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let blocks = children(&h, h.container_id);
    {
        let mut m = h.mock.borrow_mut();
        m.__set_node_layout(blocks[0], 0.0, 0.0, 200.0, 2.0);
        m.__set_node_layout(blocks[1], 0.0, 40.0, 200.0, 2.0);
    }

    // doc(hr, hr) → the rules occupy one position each, at 0 and 1.
    st.selection = Selection::node_at(&st.doc, rinch_editor_core::Pos(0)).unwrap();
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView],
        "selecting a node brings its outline into view"
    );
    assert_eq!(
        view.update_caret(&st),
        Vec::new(),
        "re-rendering the same node selection must not scroll again"
    );
    let anchor = view.scroll_anchor().expect("a node outline to scroll to");
    assert_eq!(
        overlay_kind(&h, anchor).as_deref(),
        Some("data-pm-selected"),
        "the node-selection arm anchors on the outline, not the caret"
    );

    st.selection = Selection::node_at(&st.doc, rinch_editor_core::Pos(1)).unwrap();
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView],
        "moving the node selection down the document scrolls to the new node"
    );
}

// ── review #837: the arms the PR's own fixtures do not reach ──

/// A node selection made *after* a text cursor existed must anchor on the
/// outline, not on the (now hidden) caret div, which still exists.
#[test]
fn r837_a_node_selection_after_a_cursor_anchors_on_the_outline() {
    let h = harness();
    let s = schema();
    let empty = || s.branch("paragraph", Fragment::empty()).unwrap();
    let hr = || s.branch("horizontal_rule", Fragment::empty()).unwrap();
    // doc(p(), hr) → 0[p 1]2 (hr at 2)
    let mut st = state(s.clone(), doc_node(&s, vec![empty(), hr()]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let blocks = children(&h, h.container_id);
    {
        let mut m = h.mock.borrow_mut();
        m.__set_node_layout(blocks[0], 0.0, 0.0, 200.0, 20.0);
        m.__set_node_layout(blocks[1], 0.0, 40.0, 200.0, 2.0);
    }
    cursor_at(&mut st, 1);
    view.update_caret(&st);
    assert!(view.caret.is_some(), "positive control: a caret div exists");
    st.selection = Selection::node_at(&st.doc, rinch_editor_core::Pos(2)).unwrap();
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView]
    );
    let anchor = view.scroll_anchor().expect("an outline to scroll to");
    assert_eq!(
        overlay_kind(&h, anchor).as_deref(),
        Some("data-pm-selected")
    );
}

/// The cell arm: a request once per head move, none on a repeat pass, and
/// the anchor is the HEAD cell's wash (not the fixed corner).
#[test]
fn r837_a_cell_selection_scrolls_once_per_head_move_and_anchors_on_the_head() {
    let h = harness();
    let s = schema();
    let table = rinch_editor_core::commands::build_table(&s, 3, 2).unwrap();
    let mut st = state(s.clone(), doc_node(&s, vec![table.clone()]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    // Give every node a box, stacked by id, so each cell has a distinct offset.
    {
        let mut m = h.mock.borrow_mut();
        let n = m.__node_count();
        for id in 1..n {
            m.__set_node_layout(NodeId::from_index(id), 3.0, 7.0 + id as f32, 100.0, 20.0);
        }
    }
    let map = rinch_editor_core::tables::TableMap::compute(&table, 1);
    let c00 = map.cell_at(0, 0).unwrap();
    let c11 = map.cell_at(1, 1).unwrap();
    let c21 = map.cell_at(2, 1).unwrap();
    st.selection = Selection::cell(rinch_editor_core::Pos(c00), rinch_editor_core::Pos(c11));
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView]
    );
    assert_eq!(
        view.update_caret(&st),
        Vec::new(),
        "a repeat pass scrolls nothing"
    );
    let head_style = |view: &RinchDomEditorView, head: usize| {
        let d = h.doc.borrow();
        let host = view
            .node_host_at(&st.doc, rinch_editor_core::Pos(head))
            .unwrap();
        let (ox, oy) = view.block_offset_in_container(&*d, host);
        (ox.round() as i32, oy.round() as i32)
    };
    let anchor_pos = |view: &RinchDomEditorView| {
        let a = view.scroll_anchor().expect("a wash to scroll to");
        let style = h
            .doc
            .borrow()
            .get_attribute(a.node_id(), "style")
            .unwrap_or_default();
        // Placed by `translate(x, y)`, not by insets (#906).
        let (x, y) = style
            .split(';')
            .find_map(|d| {
                let (n, v) = d.split_once(':')?;
                let args = v.trim().strip_prefix("translate(")?.strip_suffix(')')?;
                let (x, y) = args.split_once(',')?;
                let px = |s: &str| s.trim().trim_end_matches("px").parse::<f32>().ok();
                (n.trim() == "transform")
                    .then(|| Some((px(x)?, px(y)?)))
                    .flatten()
            })
            .expect("a transform");
        (x.round() as i32, y.round() as i32)
    };
    assert_eq!(
        anchor_pos(&view),
        head_style(&view, c11),
        "anchored on the head cell"
    );
    st.selection = Selection::cell(rinch_editor_core::Pos(c00), rinch_editor_core::Pos(c21));
    assert_eq!(
        view.update_caret(&st),
        vec![ViewRequest::ScrollSelectionIntoView]
    );
    assert_eq!(
        anchor_pos(&view),
        head_style(&view, c21),
        "follows the moving head"
    );
}

#[test]
fn node_selection_hides_caret_and_text_highlight() {
    let h = harness();
    let s = schema();
    let hr = s.branch("horizontal_rule", Fragment::empty()).unwrap();
    let mut st = state(s.clone(), doc_node(&s, vec![para(&s, "ab"), hr]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    // Seed a caret so there is something for the node-selection pass to clear.
    view.position_caret(1.0, 2.0, 18.0);
    assert!(view.last_caret.is_some());

    // Select the hr and run the post-layout pass.
    st.selection =
        rinch_editor_core::Selection::node_at(&st.doc, rinch_editor_core::Pos(4)).unwrap();
    view.update_caret(&st);

    // A node selection shows neither a caret nor a text highlight (the mock has
    // no geometry, so the outline itself can't be positioned here — but the
    // branch runs without panicking and leaves no stale overlays).
    assert!(
        view.last_caret.is_none(),
        "caret hidden for a node selection"
    );
    assert!(
        view.selection_rects.is_empty(),
        "no text highlight for a node selection"
    );
}
