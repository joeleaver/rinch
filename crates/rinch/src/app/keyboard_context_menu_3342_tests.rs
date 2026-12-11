//! The menu key and Shift+F10 send `contextmenu` to the focused element
//! (issue #3342), as Chrome does (measured in Chrome 159; see
//! `keyboard_context_menu.rs`): at the centre of its box clipped to the
//! viewport, or in a text control at the caret of the selection's start.
//! With no handler, a focused text control opens the built-in text menu
//! (#813) there. Driven through `handle_event`, as the desktop loop drives it.

use super::*;
use rinch_core::events::{ClickContext, KeyEventData, get_click_context};
use rinch_macros::rsx;

const VP: (u32, u32) = (800, 600);

fn key_with(app: &mut RinchApp, key: KeyCode, text: Option<&str>, modifiers: Modifiers) {
    app.handle_event(
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: text.map(str::to_string),
            modifiers,
            repeat: KeyRepeat::Unknown,
        },
        VP,
        1.0,
    );
    app.handle_event(
        PlatformEvent::KeyUp {
            key,
            logical_key: None,
            modifiers,
        },
        VP,
        1.0,
    );
}

fn key(app: &mut RinchApp, key: KeyCode) {
    key_with(app, key, None, Modifiers::default());
}

fn menu_key(app: &mut RinchApp) {
    key(app, KeyCode::ContextMenu);
}

fn shift_f10(app: &mut RinchApp) {
    key_with(app, KeyCode::F10, None, shift());
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Default::default()
    }
}

fn mount(f: impl Fn(&mut RenderScope) -> NodeHandle + 'static) -> RinchApp {
    let mut app = RinchApp::new(f);
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    app
}

fn focus(app: &mut RinchApp, node: &NodeHandle) {
    node.focus();
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    let active = {
        let d = app.doc.as_ref().unwrap().borrow();
        rinch_core::dom::DomFocus::active_element(&*d)
    };
    assert_eq!(active, Some(node.node_id()), "precondition: focused");
}

fn abs_box(app: &RinchApp, id: u64) -> (f32, f32, f32, f32) {
    let d = app.doc.as_ref().unwrap().borrow();
    painted_element_box(&d.tree, id)
}

/// Every `contextmenu` the handler saw, as its click context's point.
type Fired = Rc<RefCell<Vec<(f32, f32)>>>;

fn recorder(fired: &Fired) -> impl Fn() + 'static {
    let fired = fired.clone();
    move || {
        let ClickContext {
            mouse_x,
            mouse_y,
            modifiers,
            ..
        } = get_click_context();
        // Chrome's keyboard-sourced event carries no modifiers, Shift+F10's
        // included.
        assert_eq!(modifiers, events::ModifierState::default());
        fired.borrow_mut().push((mouse_x, mouse_y));
    }
}

// ── A focused element with a handler ────────────────────────────────────────

/// A focusable box at 100,50 sized 200x40, with a `contextmenu` handler.
fn box_page(fired: &Fired) -> (RinchApp, NodeHandle) {
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let on = Rc::new(recorder(fired));
    let app = mount(move |__scope: &mut RenderScope| {
        let on = on.clone();
        let target = rsx! {
            div {
                tabindex: "0",
                style: "position: absolute; left: 100px; top: 50px; width: 200px; height: 40px",
                oncontextmenu: move || on(),
            }
        };
        *slot_in.borrow_mut() = Some(target.clone());
        rsx! { div { {target} } }
    });
    let target = slot.borrow_mut().take().unwrap();
    (app, target)
}

#[test]
fn the_menu_key_and_shift_f10_fire_at_the_focused_elements_centre() {
    let fired: Fired = Rc::default();
    let (mut app, target) = box_page(&fired);
    focus(&mut app, &target);

    menu_key(&mut app);
    shift_f10(&mut app);
    // Chrome 159: a 200x40 box at 100,50 answers (200, 70).
    assert_eq!(*fired.borrow(), vec![(200.0, 70.0), (200.0, 70.0)]);
    assert!(!app.is_text_context_menu_open());
}

#[test]
fn other_chords_send_nothing() {
    let fired: Fired = Rc::default();
    let (mut app, target) = box_page(&fired);
    focus(&mut app, &target);

    let with = |shift, ctrl, alt| Modifiers {
        shift,
        ctrl,
        alt,
        meta: false,
    };
    key_with(
        &mut app,
        KeyCode::ContextMenu,
        None,
        with(true, false, false),
    );
    key_with(
        &mut app,
        KeyCode::ContextMenu,
        None,
        with(false, true, false),
    );
    key_with(
        &mut app,
        KeyCode::ContextMenu,
        None,
        with(false, false, true),
    );
    key_with(&mut app, KeyCode::F10, None, with(false, false, false));
    key_with(&mut app, KeyCode::F10, None, with(true, true, false));
    key_with(&mut app, KeyCode::F10, None, with(true, false, true));
    assert!(fired.borrow().is_empty(), "fired: {:?}", fired.borrow());
    // And the bare key still does.
    menu_key(&mut app);
    assert_eq!(fired.borrow().len(), 1);
}

#[test]
fn nothing_focused_sends_nothing_to_the_page() {
    // With nothing focused the event goes to `<body>` (Chrome 159); a handler
    // on an element inside it does not see it.
    let fired: Fired = Rc::default();
    let (mut app, _target) = box_page(&fired);
    menu_key(&mut app);
    shift_f10(&mut app);
    assert!(fired.borrow().is_empty());
}

#[test]
fn an_ancestors_handler_fires_at_the_focused_childs_centre() {
    let fired: Fired = Rc::default();
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let on = Rc::new(recorder(&fired));
    let mut app = mount(move |__scope: &mut RenderScope| {
        let on = on.clone();
        let child = rsx! {
            button { style: "margin-left: 40px; width: 100px; height: 20px", "child" }
        };
        *slot_in.borrow_mut() = Some(child.clone());
        rsx! {
            div {
                style: "padding: 30px; width: 400px",
                oncontextmenu: move || on(),
                {child}
            }
        }
    });
    let child = slot.borrow_mut().take().unwrap();
    focus(&mut app, &child);
    let (x, y, w, h) = abs_box(&app, child.node_id().0);
    menu_key(&mut app);
    assert_eq!(*fired.borrow(), vec![(x + w / 2.0, y + h / 2.0)]);
}

#[test]
fn the_point_is_the_centre_of_the_visible_part() {
    // 200 px tall from y = 500 in a 600 px viewport: the visible part is
    // 500..600, so y = 550 (Chrome measures the clipped box).
    let fired: Fired = Rc::default();
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let on = Rc::new(recorder(&fired));
    let mut app = mount(move |__scope: &mut RenderScope| {
        let on = on.clone();
        let target = rsx! {
            div {
                tabindex: "0",
                style: "position: absolute; left: -100px; top: 500px; width: 300px; height: 200px",
                oncontextmenu: move || on(),
            }
        };
        *slot_in.borrow_mut() = Some(target.clone());
        rsx! { div { {target} } }
    });
    let target = slot.borrow_mut().take().unwrap();
    focus(&mut app, &target);
    menu_key(&mut app);
    assert_eq!(*fired.borrow(), vec![(100.0, 550.0)]);
}

#[test]
fn a_keydown_handler_that_takes_the_key_cancels_it() {
    let fired: Fired = Rc::default();
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let on = Rc::new(recorder(&fired));
    let mut app = mount(move |__scope: &mut RenderScope| {
        let on = on.clone();
        let target = rsx! {
            div {
                tabindex: "0",
                style: "width: 200px; height: 40px",
                oncontextmenu: move || on(),
                // Takes F10, not the menu key.
                onkeydown: move |k: &KeyEventData| k.key == "F10",
            }
        };
        *slot_in.borrow_mut() = Some(target.clone());
        rsx! { div { {target} } }
    });
    let target = slot.borrow_mut().take().unwrap();
    focus(&mut app, &target);
    shift_f10(&mut app);
    assert!(fired.borrow().is_empty(), "the keydown took Shift+F10");
    menu_key(&mut app);
    assert_eq!(fired.borrow().len(), 1, "the menu key was not taken");
}

// ── Text controls ───────────────────────────────────────────────────────────

const FIELD_STYLE: &str = "width: 300px; height: 30px; padding: 0; margin: 0; \
     font-size: 16px; line-height: 20px; font-family: sans-serif";

/// A field holding "hello world", and one inside a `div` with a
/// `contextmenu` handler.
fn field_page(fired: &Fired) -> (RinchApp, NodeHandle, NodeHandle) {
    let slot: Rc<RefCell<Option<(NodeHandle, NodeHandle)>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let on = Rc::new(recorder(fired));
    let app = mount(move |__scope: &mut RenderScope| {
        let on = on.clone();
        let plain = rsx! { input { style: FIELD_STYLE, value: "hello world" } };
        let guarded = rsx! { input { style: FIELD_STYLE, value: "hello world" } };
        *slot_in.borrow_mut() = Some((plain.clone(), guarded.clone()));
        rsx! {
            div {
                {plain}
                div { style: "margin-top: 40px", oncontextmenu: move || on(), {guarded} }
            }
        }
    });
    let (plain, guarded) = slot.borrow_mut().take().unwrap();
    (app, plain, guarded)
}

/// The window x range in which the caret before byte `offset` lies: from
/// the click that first maps to `offset` to the one that first maps to the
/// next offset — the runtime's own click map, not the caret code.
fn caret_x_range(app: &mut RinchApp, input: u64, offset: usize) -> (f32, f32) {
    let (bx, by, bw, bh) = abs_box(app, input);
    let y = by + bh / 2.0;
    let doc = app.doc.clone().unwrap();
    let d = doc.borrow();
    let first = |app: &mut RinchApp, want: usize| {
        let mut x = bx;
        while x < bx + bw {
            let got = RinchApp::compute_input_cursor_from_click(
                &d.tree,
                &mut app.hit_test_font_cx,
                &mut app.hit_test_layout_cx,
                input,
                x,
                y,
            );
            if got == want {
                return x;
            }
            x += 0.25;
        }
        panic!("no x maps to offset {want}");
    };
    (first(app, offset), first(app, offset + 1))
}

fn selection_attrs(app: &RinchApp, id: u64) -> (Option<String>, Option<String>) {
    let d = app.doc.as_ref().unwrap().borrow();
    let n = d.tree.get(id).unwrap();
    let a = n.attributes();
    (
        a.get("data-selection-start").map(str::to_owned),
        a.get("data-cursor-pos").map(str::to_owned),
    )
}

/// Select bytes 2..5 with the keyboard, the head at 5 (`forward`) or at 2.
fn select_2_5(app: &mut RinchApp, forward: bool) {
    key(app, KeyCode::Home);
    if forward {
        key(app, KeyCode::ArrowRight);
        key(app, KeyCode::ArrowRight);
        for _ in 0..3 {
            key_with(app, KeyCode::ArrowRight, None, shift());
        }
    } else {
        for _ in 0..5 {
            key(app, KeyCode::ArrowRight);
        }
        for _ in 0..3 {
            key_with(app, KeyCode::ArrowLeft, None, shift());
        }
    }
}

fn assert_at_start_caret(app: &mut RinchApp, field: u64, at: (f32, f32)) {
    let (lo, hi) = caret_x_range(app, field, 2);
    assert!(
        at.0 >= lo && at.0 < hi,
        "x {} is the caret before byte 2 ({lo}..{hi})",
        at.0
    );
    let (_, by, _, bh) = abs_box(app, field);
    assert!(
        (at.1 - (by + bh / 2.0)).abs() <= 1.5,
        "y {} is halfway down the caret, in the middle of the 30 px field at {by}",
        at.1
    );
}

#[test]
fn in_a_field_with_no_handler_the_text_menu_opens_at_the_selection_start() {
    for forward in [true, false] {
        let fired: Fired = Rc::default();
        let (mut app, field, _) = field_page(&fired);
        let id = field.node_id().0;
        focus(&mut app, &field);
        select_2_5(&mut app, forward);
        let before = selection_attrs(&app, id);

        menu_key(&mut app);
        let at = app
            .open_text_menu
            .as_ref()
            .expect("the text menu opened")
            .at;
        assert_at_start_caret(&mut app, id, at);
        assert_eq!(app.focus_target, FocusTarget::Input(id));
        assert_eq!(selection_attrs(&app, id), before, "the selection is kept");
        assert!(fired.borrow().is_empty());
    }
}

#[test]
fn shift_f10_opens_the_text_menu_too() {
    let fired: Fired = Rc::default();
    let (mut app, field, _) = field_page(&fired);
    focus(&mut app, &field);
    shift_f10(&mut app);
    assert!(app.is_text_context_menu_open());
}

#[test]
fn a_handler_over_a_field_wins_at_the_caret_point() {
    let fired: Fired = Rc::default();
    let (mut app, _, guarded) = field_page(&fired);
    let id = guarded.node_id().0;
    focus(&mut app, &guarded);
    select_2_5(&mut app, false);

    menu_key(&mut app);
    assert!(!app.is_text_context_menu_open(), "the app's handler wins");
    let got = fired.borrow().clone();
    assert_eq!(got.len(), 1);
    assert_at_start_caret(&mut app, id, got[0]);
    assert_eq!(app.focus_target, FocusTarget::Input(id));
}

#[test]
fn the_text_menu_the_key_opened_stays_open_until_escape() {
    // The key's release, and the frame after it, leave the menu open.
    let fired: Fired = Rc::default();
    let (mut app, field, _) = field_page(&fired);
    focus(&mut app, &field);
    menu_key(&mut app);
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    assert!(app.is_text_context_menu_open());
    key(&mut app, KeyCode::Escape);
    assert!(!app.is_text_context_menu_open());
    assert!(fired.borrow().is_empty());
}

#[test]
fn in_an_empty_field_the_point_is_its_caret_not_its_centre() {
    // An empty 300 px field with no padding: the caret is at its left edge,
    // where Chrome puts the point, not at the box's centre (review of #3342).
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let mut app = mount(move |__scope: &mut RenderScope| {
        let field = rsx! { input { style: FIELD_STYLE, value: "" } };
        *slot_in.borrow_mut() = Some(field.clone());
        rsx! { div { style: "padding: 20px", {field} } }
    });
    let field = slot.borrow_mut().take().unwrap();
    let id = field.node_id().0;
    focus(&mut app, &field);

    menu_key(&mut app);
    let at = app
        .open_text_menu
        .as_ref()
        .expect("the text menu opened")
        .at;
    let (bx, by, _, bh) = abs_box(&app, id);
    assert!(
        at.0 >= bx && at.0 <= bx + 2.0,
        "x {} is the empty field's caret at its left edge {bx}",
        at.0
    );
    assert!(
        (at.1 - (by + bh / 2.0)).abs() <= 1.5,
        "y {} is halfway down the caret",
        at.1
    );
}

// ── The rich-text editor ────────────────────────────────────────────────────

#[test]
fn in_the_editor_the_text_menu_opens_at_the_selection_start() {
    use rinch_editor_core::{Pos, Selection};
    let slot: Rc<RefCell<Option<(NodeHandle, crate::editor::EditorHandle)>>> =
        Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let mut app = mount(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let (container, handle) = crate::editor::mount_editor(scope);
        handle.load_html("<p>one two</p><p>three four</p>");
        container.set_attribute(
            "style",
            "width: 400px; height: 200px; font-size: 16px; line-height: 24px; \
             font-family: sans-serif",
        );
        root.append_child(&container);
        *slot_in.borrow_mut() = Some((container, handle));
        root
    });
    let (container, handle) = slot.borrow_mut().take().unwrap();
    let id = container.node_id().0;
    focus(&mut app, &container);
    assert_eq!(app.focus_target, FocusTarget::Editor(id));
    // A forward selection over both blocks: its start (3) is on the first
    // line and its head (14) on the second, so the two carets differ in y.
    handle.set_selection(Selection::text(Pos(3), Pos(14)));
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);

    menu_key(&mut app);
    let at = app
        .open_text_menu
        .as_ref()
        .expect("the text menu opened")
        .at;
    let (x, y, h) = app.editor_caret_point(&handle, Pos(3)).unwrap();
    // The drawn caret is the glyphs' height inside the line box that
    // `editor_caret_point` answers, so the midpoints agree within a pixel.
    assert!(
        (at.0 - x).abs() < 0.01 && (at.1 - (y + h / 2.0)).abs() <= 1.0,
        "{at:?} at the start caret ({x}, {y}, {h})"
    );
    let (_, head_y, _) = app.editor_caret_point(&handle, Pos(14)).unwrap();
    assert!(head_y > y, "the head is on a later line");
    assert_eq!(app.focus_target, FocusTarget::Editor(id));
    assert_eq!(handle.selection(), Selection::text(Pos(3), Pos(14)));

    key(&mut app, KeyCode::Escape);
    assert!(!app.is_text_context_menu_open());
}

/// The editor's start caret on a blank line, and in an empty editor: the
/// caret's own place, not the centre of the 400x200 editor (review of #3342).
#[test]
fn in_the_editor_a_blank_line_gives_its_caret() {
    use rinch_editor_core::{Pos, Selection};
    for (html, pos) in [("<p>one</p><p></p><p>two</p>", 6), ("<p></p>", 1)] {
        let slot: Rc<RefCell<Option<(NodeHandle, crate::editor::EditorHandle)>>> =
            Rc::new(RefCell::new(None));
        let slot_in = slot.clone();
        let mut app = mount(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let (container, handle) = crate::editor::mount_editor(scope);
            handle.load_html(html);
            container.set_attribute(
                "style",
                "width: 400px; height: 200px; font-size: 16px; line-height: 24px; \
                 font-family: sans-serif",
            );
            root.append_child(&container);
            *slot_in.borrow_mut() = Some((container, handle));
            root
        });
        let (container, handle) = slot.borrow_mut().take().unwrap();
        let id = container.node_id().0;
        focus(&mut app, &container);
        handle.set_selection(Selection::cursor(Pos(pos)));
        app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);

        menu_key(&mut app);
        let at = app
            .open_text_menu
            .as_ref()
            .expect("the text menu opened")
            .at;
        let (bx, by, _, _) = abs_box(&app, id);
        // The blank line is the second (24 px lines) or the first, whatever
        // the editor's own padding; its caret is near the left edge.
        let line = if pos == 6 { 1.0 } else { 0.0 };
        if pos == 6 {
            let (_, y1, h1) = app.editor_caret_point(&handle, Pos(2)).unwrap();
            let (_, y3, _) = app.editor_caret_point(&handle, Pos(9)).unwrap();
            assert!(
                at.1 > y1 + h1 && at.1 < y3,
                "{html}: y {} lies between the lines around it ({y1}, {y3})",
                at.1
            );
        }
        assert!(
            at.1 < by + 24.0 * (line + 1.0) + 24.0,
            "{html}: y {} is on line {line}, not the editor's centre {}",
            at.1,
            by + 100.0
        );
        assert!(
            at.0 < bx + 40.0,
            "{html}: x {} is at the line's start, not the centre {}",
            at.0,
            bx + 200.0
        );
    }
}
