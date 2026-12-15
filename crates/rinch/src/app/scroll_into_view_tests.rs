use super::*;
use std::cell::Cell;

// #203 PR2 follow-up. `apply_scroll_into_view` decides whether an element
// is visible and how far to scroll to make it so. "Visible" is a statement
// about where the element is *painted*, but the walk this replaced summed
// `layout.y` up the parent chain — so any transform between the scroll
// container and the target sent the scroll somewhere the element is not.
// It is the path Tab focus navigation uses, so the symptom is Tab landing
// on a control and scrolling it off screen.
//
// Expected scroll offsets below are hand-computed from the CSS, and each
// test states the value the layout-space walk produced so a regression to
// it fails rather than passing on an overlap.

/// Mount `container_children` inside a 400x200 `overflow-y: auto` container
/// (itself inside `outer_style`), request scroll-into-view on the node the
/// builder marks, and report the container's resulting scroll offset.
///
/// `children` is a list of `(style, nested_style_or_empty)`: a non-empty
/// second entry wraps the child around one `50px` target, and the target is
/// what gets scrolled into view. Exactly one entry may be a wrapper.
fn scroll_after_request(
    outer_style: &'static str,
    children: &[(&'static str, &'static str)],
) -> f64 {
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let children: Vec<(&'static str, &'static str)> = children.to_vec();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "position: relative; width: 800px; height: 600px");
        let outer = scope.create_element("div");
        outer.set_attribute("style", outer_style);
        let container = scope.create_element("div");
        container.set_attribute(
            "style",
            "position: absolute; left: 0; top: 0; width: 400px; height: 200px; \
                 overflow-y: auto",
        );
        let mut target_id = None;
        for (style, nested) in &children {
            let child = scope.create_element("div");
            child.set_attribute("style", style);
            if !nested.is_empty() {
                let target = scope.create_element("div");
                target.set_attribute("style", nested);
                child.append_child(&target);
                target_id = Some(target.node_id().0);
            }
            container.append_child(&child);
        }
        outer.append_child(&container);
        root.append_child(&outer);
        ids_in.set(Some((
            container.node_id().0,
            target_id.expect("one child must carry the target"),
        )));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (container_id, target_id) = ids.get().expect("ids captured at mount");

    {
        let doc = app.doc.as_ref().expect("mounted");
        let mut d = doc.borrow_mut();
        d.request_scroll_into_view(rinch_core::dom::NodeId(target_id));
        // The real caller (`set_focus_target`) dirties the DOM on the same
        // pass; `resolve_and_repaint` short-circuits on a clean tree and
        // would never reach `apply_scroll_into_view`.
        d.tree.invalidation.dirty_nodes.insert(target_id);
    }
    app.resolve_and_repaint(800.0, 600.0);

    app.doc.as_ref().unwrap().borrow().tree.nodes[container_id]
        .scroll_offset
        .1
}

/// A target its wrapper translates *up* into the visible band. Layout puts
/// it below the fold; paint does not. Nothing should move.
#[test]
fn a_translated_subtree_already_in_view_is_not_scrolled() {
    // spacer 0..500, wrapper 500..600 (translated -400 → paints 100..200),
    // target 500..550 by layout, painted 100..150 — inside [0, 200].
    let scroll = scroll_after_request(
        "position: relative",
        &[
            ("height: 500px", ""),
            (
                "transform: translateY(-400px); height: 100px",
                "height: 50px",
            ),
        ],
    );
    assert_eq!(scroll, 0.0, "the painted target is already visible");
    // The layout-space walk read `rel_y = 500`, called it below the fold
    // and scrolled to 550 - 200 = 350 — pushing a visible element away.
    assert_ne!(scroll, 350.0, "the layout box is not what visibility means");
}

/// The same fault in the other direction: layout says visible, paint says
/// far below. This is the one that strands a Tab target off screen.
#[test]
fn a_translated_subtree_below_the_fold_is_scrolled_to() {
    // wrapper 0..100 translated +400 → target painted 400..450; the
    // container shows [0, 200], so it must scroll 450 - 200 = 250.
    let scroll = scroll_after_request(
        "position: relative",
        &[
            (
                "transform: translateY(400px); height: 100px",
                "height: 50px",
            ),
            ("height: 800px", ""),
        ],
    );
    assert_eq!(scroll, 250.0);
    assert_ne!(
        scroll, 0.0,
        "the layout-space walk thought a target painted 400px down was visible"
    );
}

/// The scale case, and the reason there is no division anywhere in the fix.
/// `paint_node` composes the zoom's transform about the zoom's *own*
/// origin, which the scroll moves too — so the painted box tracks the
/// scroll 1:1 however deep the scale. Halving the distance "to undo the
/// scale" would leave the element still cut off.
#[test]
fn a_scaled_subtree_scrolls_by_the_painted_distance() {
    // The zoom box sits at the container's origin under scale(2) about its
    // own top-left. Its 150px of top padding puts the target's layout box
    // at 150..200, so the target paints at 300..400. The container shows
    // [0, 200] → scroll 400 - 200 = 200, not 100.
    // (Padding, not a margin on the target: a margin collapses through the
    // wrapper and moves the wrapper instead, which is a different fixture.)
    let scroll = scroll_after_request(
        "position: relative",
        &[
            (
                "transform: scale(2); transform-origin: 0 0; \
                     height: 400px; padding-top: 150px",
                "height: 50px",
            ),
            ("height: 800px", ""),
        ],
    );
    assert_eq!(scroll, 200.0, "the painted distance, not half of it");
    assert_ne!(
        scroll, 100.0,
        "dividing by the composed scale leaves the target below the fold"
    );
    assert_ne!(
        scroll, 0.0,
        "the layout-space walk saw a 150..200 box and called it visible"
    );
}

/// The container's *own* transform must be **inverted out**, not merely
/// subtracted: `scroll_offset` moves content in the container's own space,
/// so the measurement has to be taken there.
///
/// A scale on the container is what separates the two. Under `scale(2)` a
/// target 350 container-pixels down paints 700 viewport-pixels below the
/// container's painted origin, so subtracting that origin — which is exact
/// for a translate, and is why this test scales rather than translates —
/// would scroll roughly twice as far as the content can justify.
#[test]
fn the_containers_own_scale_does_not_change_the_scroll() {
    // Content: 300 + 50 + 1650 = 2000, so max_scroll is 1800 and neither
    // candidate answer is clamped. Target at container-local 300..350;
    // the container shows [0, 200] → scroll 350 - 200 = 150.
    let children: &[(&'static str, &'static str)] = &[
        ("height: 300px", ""),
        ("height: 50px", "height: 50px"),
        ("height: 1650px", ""),
    ];
    let plain = scroll_after_request("position: relative", children);
    let scaled = scroll_after_request(
        "position: relative; transform: scale(2); transform-origin: 0 0",
        children,
    );

    assert_eq!(plain, 150.0);
    assert_eq!(
        scaled, plain,
        "a transform on the container itself moves the container, not its content"
    );
    // Measuring in viewport space would have read the target's painted
    // bottom as 700 below the container's painted origin and scrolled 500.
    assert_ne!(scaled, 500.0, "the container's own scale must divide out");
}

// ── the editor caret ────────────────────────────────────────────────────

/// The caret moving below the fold of a scroll container scrolls it into view
/// — the editor's half of this machinery, end to end over a real editor in a
/// real `overflow-y: auto` scroller.
///
/// `RinchDomEditorView::update_caret` has always returned
/// `ViewRequest::ScrollSelectionIntoView`, and `EditorHandle::update_caret`
/// used to throw the vector away, so the request had no consumer anywhere in
/// the tree and typing past the bottom of a scroller left the caret off
/// screen. The handle now fulfils it as a `scroll_into_view()` on the caret
/// element, and the runtime applies it *in the same frame* as the caret pass
/// that raised it (the drain at the top of `resolve_and_repaint` runs before
/// that pass, so a request made there would otherwise wait for an unrelated
/// relayout).
///
/// The second half of the test is the gate: the caret pass runs on **every**
/// frame, so an ungated request would re-scroll for ever and a user who
/// wheel-scrolled away from their caret would be dragged back to it.
#[cfg(feature = "windowing")]
#[test]
fn a_caret_move_below_the_fold_scrolls_the_editor_into_view() {
    use rinch_editor_core::{Pos, Selection};

    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let handle = crate::editor::create_editor();
    // 40 paragraphs: far taller than the 120px scroller, so a cursor in the
    // last one is well below the fold.
    let html: String = (0..40).map(|i| format!("<p>line {i}</p>")).collect();
    assert!(handle.load_html(&html));
    let handle_in = handle.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px");
        let scroller = scope.create_element("div");
        scroller.set_attribute("style", "width: 400px; height: 120px; overflow-y: auto");
        let editor = handle_in.mount(scope);
        scroller.append_child(&editor);
        root.append_child(&scroller);
        ids_in.set(Some((scroller.node_id().0, editor.node_id().0)));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (scroller_id, editor_id) = ids.get().expect("ids captured at mount");

    // The caret pass only renders the *focused* editor's overlays.
    app.focus_target = FocusTarget::Editor(editor_id);

    let scroll_of = |app: &RinchApp| {
        app.doc.as_ref().unwrap().borrow().tree.nodes[scroller_id]
            .scroll_offset
            .1
    };
    // One frame of the real input path: the handler refreshes the overlays
    // (which moves the caret and raises the request), and the repaint it
    // schedules resolves layout and applies the scroll.
    let frame = |app: &mut RinchApp| {
        app.refresh_editor_overlays();
        app.resolve_and_repaint(800.0, 600.0);
    };

    // A cursor at the very top of the document: already visible, no scroll.
    handle.set_selection(Selection::cursor(Pos(1)));
    frame(&mut app);
    assert_eq!(
        scroll_of(&app),
        0.0,
        "a caret already in view must not move the scroller"
    );

    // Now put the cursor in the last paragraph. doc(p*40) with "line N" in
    // each: the final paragraph's content starts well past the fold.
    let doc = handle.doc();
    handle.set_selection(Selection::cursor(Pos(doc.content_size() - 1)));
    frame(&mut app);

    let scrolled = scroll_of(&app);
    assert!(
        scrolled > 0.0,
        "a caret below the fold scrolls the container (got {scrolled})"
    );
    assert!(caret_is_visible(&app, scroller_id), "and lands it in view");

    // Every subsequent frame re-runs the caret pass with the same selection.
    // Nothing may move again — this is the gate that keeps a wheel-scroll
    // from being undone on the next frame.
    for _ in 0..3 {
        frame(&mut app);
    }
    assert_eq!(
        scroll_of(&app),
        scrolled,
        "a repeat caret pass on an unchanged selection scrolls no further"
    );

    // And the user scrolling away stays scrolled away.
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.tree.nodes[scroller_id].scroll_offset.1 = 0.0;
        d.tree.invalidation.dirty_nodes.insert(scroller_id);
    }
    frame(&mut app);
    assert_eq!(
        scroll_of(&app),
        0.0,
        "the caret pass must not drag a user who scrolled away back to the caret"
    );
}

/// The other native path, and why `apply_scroll_into_view` had to be called a
/// second time inside `resolve_and_repaint`.
///
/// When the caret moves because the *document* changed — typing, a remote
/// collaboration delta, a programmatic edit — nothing calls
/// `refresh_editor_overlays`; the caret moves in `resolve_and_repaint`'s own
/// post-layout pass. That pass runs *after* the frame's one drain, and it then
/// consumes the dirty set it produced, so the next frame short-circuits on a
/// clean tree and the request sits in the queue until some unrelated relayout
/// comes along. Applying it in-frame, against the re-resolve the pass already
/// does, is what makes typing past the bottom of a scroller work.
#[cfg(feature = "windowing")]
#[test]
fn typing_below_the_fold_scrolls_within_the_same_frame() {
    use rinch_editor_core::{Pos, Selection};

    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let handle = crate::editor::create_editor();
    let html: String = (0..40).map(|i| format!("<p>line {i}</p>")).collect();
    assert!(handle.load_html(&html));
    let handle_in = handle.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px");
        let scroller = scope.create_element("div");
        scroller.set_attribute("style", "width: 400px; height: 120px; overflow-y: auto");
        let editor = handle_in.mount(scope);
        scroller.append_child(&editor);
        root.append_child(&scroller);
        ids_in.set(Some((scroller.node_id().0, editor.node_id().0)));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (scroller_id, editor_id) = ids.get().expect("ids captured at mount");
    app.focus_target = FocusTarget::Editor(editor_id);

    let scroll_of = |app: &RinchApp| {
        app.doc.as_ref().unwrap().borrow().tree.nodes[scroller_id]
            .scroll_offset
            .1
    };
    assert_eq!(scroll_of(&app), 0.0);

    // Type at the very end of the document. The edit patches the host, so this
    // frame does not short-circuit — and the caret it moves is raised inside
    // the frame's own caret pass, not by an input handler beforehand.
    let doc = handle.doc();
    handle.set_selection(Selection::cursor(Pos(doc.content_size() - 1)));
    assert!(handle.insert_text("!"));
    app.resolve_and_repaint(800.0, 600.0);

    let scrolled = scroll_of(&app);
    assert!(
        scrolled > 0.0,
        "the scroll must land in the frame that moved the caret (got {scrolled})"
    );
    assert!(caret_is_visible(&app, scroller_id));
}

/// Whether the focused editor's caret overlay paints inside `scroller`'s
/// visible band — the same question `apply_scroll_into_view` asks, read back.
#[cfg(feature = "windowing")]
fn caret_is_visible(app: &RinchApp, scroller_id: u64) -> bool {
    let doc = app.doc.as_ref().unwrap();
    let d = doc.borrow();
    let caret = d
        .tree
        .nodes
        .iter()
        .map(|(id, _)| id)
        .find(|&id| {
            d.tree
                .nodes
                .get(id)
                .is_some_and(|n| n.attributes().contains_key("data-pm-caret"))
        })
        .expect("a caret overlay exists");
    let painted = rinch_dom::paint::painted_border_box(&d.tree, caret, 1.0);
    let local = |y: f64| {
        rinch_dom::paint::point_in_painted_box(&d.tree, scroller_id, 1.0, painted.x0, y)
            .map(|(_, ly)| ly)
    };
    let (Some(top), Some(bottom)) = (local(painted.y0), local(painted.y1)) else {
        return false;
    };
    let visible_height = d.client_height(rinch_core::dom::NodeId(scroller_id));
    top >= -0.5 && bottom <= visible_height + 0.5
}
