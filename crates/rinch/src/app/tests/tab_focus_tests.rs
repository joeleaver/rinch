use super::*;
use rinch_core::events::{InputCallback, register_input_handler};
use std::cell::Cell;

/// Mount an `<input>` followed by a `tabindex="0"` div carrying a live
/// click handler. Returns the app, both node ids, and the click counter.
fn mount_input_and_div() -> (RinchApp, u64, u64, Rc<Cell<usize>>) {
    let clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
    let clicks_in = clicks.clone();
    let oninput_id = register_input_handler(InputCallback::new(|_| {}));
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let input = scope.create_element("input");
        input.set_attribute("style", "width: 200px; height: 30px");
        input.set_attribute("data-oninput", &oninput_id.0.to_string());
        let div = scope.create_element("div");
        div.set_attribute("style", "width: 200px; height: 40px");
        div.set_attribute("tabindex", "0");
        let rid = scope.register_handler({
            let clicks = clicks_in.clone();
            move || clicks.set(clicks.get() + 1)
        });
        div.set_attribute("data-rid", &rid.0.to_string());
        root.append_child(&input);
        root.append_child(&div);
        ids_in.set(Some((input.node_id().0, div.node_id().0)));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (input_id, div_id) = ids.get().expect("node ids captured at mount");
    (app, input_id, div_id, clicks)
}

fn key(app: &mut RinchApp, key: KeyCode, text: Option<&str>, shift: bool) {
    app.handle_event(
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: text.map(str::to_string),
            modifiers: Modifiers {
                shift,
                ..Default::default()
            },
            repeat: KeyRepeat::Unknown,
        },
        (800, 600),
        1.0,
    );
}

fn click(app: &mut RinchApp, x: f32, y: f32) {
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
    app.handle_event(
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
        (800, 600),
        1.0,
    );
}

/// `(is_focused, is_focus_visible)` for a node.
fn focus_bits(app: &RinchApp, id: u64) -> (bool, bool) {
    let d = app.doc.as_ref().unwrap().borrow();
    let n = d.tree.get(id).unwrap();
    (n.is_focused, n.is_focus_visible)
}

fn abs_center(app: &RinchApp, id: u64) -> (f32, f32) {
    let d = app.doc.as_ref().unwrap().borrow();
    // The same walk the click/hit paths use (scroll offsets included), so
    // these clicks stay on target if a fixture ever gains a scroller.
    let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, id);
    (ax + ax_w / 2.0, ay + ay_h / 2.0)
}

/// #228, the trap itself: Tab must advance past a `tabindex="0"` node in
/// both directions, tearing each owner down as it goes. Before the fix the
/// second Tab recomputed the same target forever while the input kept
/// focus, keys, and IME.
#[test]
fn tab_advances_past_a_tabindex_node() {
    let (mut app, input_id, div_id, _clicks) = mount_input_and_div();

    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(
        app.focused_input_node_id,
        Some(input_id),
        "first Tab focuses the input"
    );

    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(div_id),
        "second Tab must move to the tabindex div (pre-#228 it stuck on the input)"
    );
    assert_eq!(
        app.focused_input_node_id, None,
        "the input's focus state is torn down"
    );
    assert_eq!(focus_bits(&app, input_id), (false, false));
    assert_eq!(
        focus_bits(&app, div_id),
        (true, true),
        "the div holds :focus and :focus-visible"
    );

    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(
        app.focused_input_node_id,
        Some(input_id),
        "third Tab wraps back to the input — the Node teardown ran"
    );
    assert_eq!(focus_bits(&app, div_id), (false, false));
    assert_eq!(focus_bits(&app, input_id), (true, true));

    key(&mut app, KeyCode::Tab, None, true);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(div_id),
        "Shift+Tab moves backwards onto the div"
    );
}

/// Enter and Space on a keyboard-focused generic node each dispatch its
/// click handler exactly once.
#[test]
fn enter_and_space_activate_the_focused_node() {
    let (mut app, _input_id, div_id, clicks) = mount_input_and_div();
    key(&mut app, KeyCode::Tab, None, false);
    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(app.focus_target, FocusTarget::Node(div_id));

    key(&mut app, KeyCode::Enter, None, false);
    assert_eq!(clicks.get(), 1, "Enter dispatches the click handler once");

    key(&mut app, KeyCode::Space, Some(" "), false);
    assert_eq!(clicks.get(), 2, "Space dispatches the click handler once");
}

/// The fallback path, for a backend that answers [`KeyRepeat::Unknown`]:
/// with no flag on the press, activation latches until the matching KeyUp
/// — one physical press, one activation (a held Space on the web activates
/// exactly once). A backend that *does* answer is believed instead; see
/// `key_repeat_tests` (issue #463).
#[test]
fn held_key_activates_once_per_physical_press() {
    let (mut app, _input_id, div_id, clicks) = mount_input_and_div();
    key(&mut app, KeyCode::Tab, None, false);
    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(app.focus_target, FocusTarget::Node(div_id));

    key(&mut app, KeyCode::Enter, None, false);
    key(&mut app, KeyCode::Enter, None, false); // OS auto-repeat
    key(&mut app, KeyCode::Enter, None, false); // OS auto-repeat
    assert_eq!(clicks.get(), 1, "auto-repeat must not re-activate");

    app.handle_event(
        PlatformEvent::KeyUp {
            key: KeyCode::Enter,
            logical_key: None,
            modifiers: Modifiers::default(),
        },
        (800, 600),
        1.0,
    );
    key(&mut app, KeyCode::Enter, None, false);
    assert_eq!(clicks.get(), 2, "a fresh press after KeyUp activates again");
}

/// A mousedown outside the focused node releases the arbiter claim right
/// away — even for presses that never reach `handle_click` (empty space,
/// draggables, scrollbars) — so an invisible claim can't keep swallowing
/// Enter.
#[test]
fn mousedown_outside_releases_the_node_claim() {
    let (mut app, _input_id, div_id, clicks) = mount_input_and_div();
    key(&mut app, KeyCode::Tab, None, false);
    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(app.focus_target, FocusTarget::Node(div_id));

    // Far below the content: hits empty space (or at most the root), not
    // the div's subtree.
    click(&mut app, 700.0, 500.0);
    assert_eq!(
        app.focus_target,
        FocusTarget::None,
        "an outside press must release the Node claim"
    );
    key(&mut app, KeyCode::Enter, None, false);
    assert_eq!(clicks.get(), 0, "the blurred node must not activate");
}

/// A focused node with no live `data-rid` in its ancestor chain: Enter is
/// a quiet no-op (no panic) and Tab keeps moving.
#[test]
fn node_without_handler_neither_panics_nor_swallows_tab() {
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let a = scope.create_element("div");
        a.set_attribute("style", "width: 100px; height: 40px");
        a.set_attribute("tabindex", "0");
        let b = scope.create_element("div");
        b.set_attribute("style", "width: 100px; height: 40px");
        b.set_attribute("tabindex", "0");
        root.append_child(&a);
        root.append_child(&b);
        ids_in.set(Some((a.node_id().0, b.node_id().0)));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (a_id, b_id) = ids.get().unwrap();

    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(app.focus_target, FocusTarget::Node(a_id));
    key(&mut app, KeyCode::Enter, None, false);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(a_id),
        "Enter is a no-op"
    );
    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(b_id),
        "Tab still advances"
    );
}

/// Pointer interaction drops the keyboard focus ring; a click inside the
/// focused node keeps its focus (and still dispatches the click handler).
///
/// RE-RATIFIED for #147 (maintainer decision 2, 2026-08-27). The
/// assertions are unchanged but their reason is not: this row was the
/// other half of #239's "a pointer press only ever *releases* a Node
/// claim" split — a press inside the focused node was the one case that
/// kept it. Now a press claims the nearest focusable ancestor outright, so
/// "keeps focus" here is a re-press onto the node that already owns the
/// claim rather than an exemption from a release. `:focus-visible` still
/// drops, because that is about the input modality, not the claim.
#[test]
fn pointer_click_clears_the_ring_but_keeps_focus() {
    let (mut app, _input_id, div_id, clicks) = mount_input_and_div();
    key(&mut app, KeyCode::Tab, None, false);
    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(focus_bits(&app, div_id), (true, true));

    let (cx, cy) = abs_center(&app, div_id);
    click(&mut app, cx, cy);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(div_id),
        "a click inside the focused node keeps its focus"
    );
    assert_eq!(
        focus_bits(&app, div_id),
        (true, false),
        "pointer interaction clears :focus-visible but not :focus"
    );
    assert_eq!(clicks.get(), 1, "the click itself still dispatches");
}

/// The behaviour change #147 decision 2 buys, pinned: a click-focused div
/// **consumes** Enter/Space.
///
/// Before the mousedown claim a pointer click left the arbiter at `None`,
/// so Enter missed the `FocusTarget::Node` activation guard and fell
/// through to `handle_enter` (the input commit / submit path). Now the
/// click owns the keyboard and Enter activates the node — the same key,
/// routed somewhere else.
#[test]
fn a_click_focused_node_consumes_enter_instead_of_falling_through() {
    let (mut app, _input_id, div_id, clicks) = mount_input_and_div();

    let (cx, cy) = abs_center(&app, div_id);
    click(&mut app, cx, cy);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(div_id),
        "the press claims the keyboard"
    );
    assert_eq!(clicks.get(), 1, "the click itself dispatched");

    key(&mut app, KeyCode::Enter, None, false);
    assert_eq!(
        clicks.get(),
        2,
        "Enter now activates the click-focused node (pre-#147 it fell \
             through to handle_enter and the node never saw it)"
    );
}

/// A press on a **disabled** focusable claims nothing — the same rule that
/// keeps it out of the Tab order, applied to the pointer.
#[test]
fn a_press_on_a_disabled_node_claims_nothing() {
    let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let d = scope.create_element("div");
        d.set_attribute("style", "width: 200px; height: 40px");
        d.set_attribute("tabindex", "0");
        // The spelling every in-tree writer actually uses (issue #147's
        // free row): a bare boolean attribute, not the literal "true".
        d.set_attribute("data-disabled", "");
        root.append_child(&d);
        id_in.set(Some(d.node_id().0));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let d_id = id.get().unwrap();

    let (cx, cy) = abs_center(&app, d_id);
    click(&mut app, cx, cy);
    assert_eq!(
        app.focus_target,
        FocusTarget::None,
        "a disabled node takes no focus from a pointer press"
    );
}

/// `request_focus` / `NodeHandle::focus()` on a tabindex node takes Node
/// focus (it was a silent no-op before #228). Programmatic focus is not
/// keyboard-driven, so no focus ring.
#[test]
fn request_focus_takes_node_focus_programmatically() {
    let (mut app, _input_id, div_id, _clicks) = mount_input_and_div();
    app.try_focus_input(div_id);
    assert_eq!(app.focus_target, FocusTarget::Node(div_id));
    assert_eq!(focus_bits(&app, div_id), (true, false));
}

/// Tab after a pointer click anchors at the clicked position: the click
/// focuses the deepest hit element, and Tab resolves upward to its nearest
/// focusable ancestor rather than restarting from the top.
#[test]
fn tab_after_click_anchors_at_the_clicked_position() {
    let oninput_id = register_input_handler(InputCallback::new(|_| {}));
    let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let input = scope.create_element("input");
        input.set_attribute("style", "width: 200px; height: 30px");
        input.set_attribute("data-oninput", &oninput_id.0.to_string());
        let mid = scope.create_element("div");
        mid.set_attribute("style", "width: 200px; height: 40px");
        mid.set_attribute("tabindex", "0");
        let last = scope.create_element("div");
        last.set_attribute("style", "width: 200px; height: 40px");
        last.set_attribute("tabindex", "0");
        root.append_child(&input);
        root.append_child(&mid);
        root.append_child(&last);
        ids_in.set(Some((mid.node_id().0, last.node_id().0)));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (mid_id, last_id) = ids.get().unwrap();

    let (cx, cy) = abs_center(&app, mid_id);
    click(&mut app, cx, cy);
    // RE-RATIFIED for #147 (maintainer decision 2, 2026-08-27). This row
    // asserted `FocusTarget::None` — "a pointer click does not claim
    // arbiter Node focus" — as the intended #228/#239 split. That decision
    // was deliberately **reversed**: a mousedown now claims the nearest
    // focusable ancestor, matching the web, because without it a
    // click-focused custom control has dead Enter/Space and a registered
    // focus target hears nothing until it is reached by Tab — the reported
    // defect. Tab anchoring, what this test is actually about, is unchanged
    // either way.
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(mid_id),
        "a pointer click claims arbiter Node focus (#147 decision 2)"
    );

    key(&mut app, KeyCode::Tab, None, false);
    assert_eq!(
        app.focus_target,
        FocusTarget::Node(last_id),
        "Tab continues from the clicked node, not from the top"
    );
}

/// `data-disabled` / `tabindex="-1"` remove only the node from the Tab
/// order, not its subtree (web semantics).
///
/// Both spellings of the boolean attribute count (issue #147's free row):
/// the probe used to demand the literal `"true"`, which **nothing in the
/// tree ever writes** — the one in-tree writer (`select_widget.rs`, for a
/// disabled `<option>`) writes `""` — so every disabled control stayed
/// tabbable and only this test's own fixture was ever caught.
#[test]
fn disabled_and_negative_tabindex_skip_only_the_node() {
    let ids: Rc<Cell<Option<[u64; 5]>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let disabled_wrap = scope.create_element("div");
        disabled_wrap.set_attribute("style", "width: 200px; height: 60px");
        disabled_wrap.set_attribute("tabindex", "0");
        disabled_wrap.set_attribute("data-disabled", "true");
        let child_a = scope.create_element("div");
        child_a.set_attribute("style", "width: 100px; height: 40px");
        child_a.set_attribute("tabindex", "0");
        disabled_wrap.append_child(&child_a);
        let neg_wrap = scope.create_element("div");
        neg_wrap.set_attribute("style", "width: 200px; height: 60px");
        neg_wrap.set_attribute("tabindex", "-1");
        let child_b = scope.create_element("div");
        child_b.set_attribute("style", "width: 100px; height: 40px");
        child_b.set_attribute("tabindex", "0");
        neg_wrap.append_child(&child_b);
        // The spelling in-tree writers actually produce.
        let bare_disabled = scope.create_element("div");
        bare_disabled.set_attribute("style", "width: 200px; height: 40px");
        bare_disabled.set_attribute("tabindex", "0");
        bare_disabled.set_attribute("data-disabled", "");
        root.append_child(&disabled_wrap);
        root.append_child(&neg_wrap);
        root.append_child(&bare_disabled);
        ids_in.set(Some([
            disabled_wrap.node_id().0,
            child_a.node_id().0,
            neg_wrap.node_id().0,
            child_b.node_id().0,
            bare_disabled.node_id().0,
        ]));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let [disabled_wrap, child_a, neg_wrap, child_b, bare_disabled] = ids.get().unwrap();

    let focusable = app.collect_focusable_nodes();
    assert!(
        !focusable.contains(&disabled_wrap),
        "a disabled node is not tabbable"
    );
    assert!(
        !focusable.contains(&bare_disabled),
        "`data-disabled=\"\"` is a boolean attribute, and disables too \
             (the probe used to demand the literal \"true\" and matched nothing)"
    );
    assert!(
        !focusable.contains(&neg_wrap),
        "a tabindex=\"-1\" node is not tabbable"
    );
    assert!(
        focusable.contains(&child_a),
        "children of a disabled node stay tabbable"
    );
    assert!(
        focusable.contains(&child_b),
        "children of a tabindex=\"-1\" node stay tabbable"
    );
}
