//! An editable rich-text editor is a Tab stop with no `tabindex` (#3470).
//!
//! Chrome puts an editable `contenteditable` in the sequential focus order at
//! `0` and leaves a non-editable element out; an explicit `tabindex` wins
//! either way. Before #3470 desktop skipped every editor without a `tabindex`:
//! Tab from the button before it went to the button after it.
//!
//! Each page is `<button>` · editor · `<button>`, driven through the real
//! `PlatformEvent` path from no focus at all, so the first Tab lands on the
//! first button.

use super::*;

const VP: (u32, u32) = (800, 600);

struct Page {
    app: RinchApp,
    container: u64,
    before: u64,
    after: u64,
    handle: crate::editor::EditorHandle,
}

/// The page, the editor's container given `tabindex` when it is `Some` and
/// the editor switched to read-only when `read_only`.
fn page(tabindex: Option<&'static str>, read_only: bool) -> Page {
    type Ids = (u64, u64, u64, crate::editor::EditorHandle);
    let slot: Rc<RefCell<Option<Ids>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let before = scope.create_element("button");
        before.set_attribute("style", "width: 80px; height: 24px");
        root.append_child(&before);
        let (container, handle) = crate::editor::mount_editor(scope);
        handle.load_html("<p>text</p>");
        container.set_attribute(
            "style",
            "width: 400px; height: 100px; font-size: 16px; line-height: 24px",
        );
        if let Some(t) = tabindex {
            container.set_attribute("tabindex", t);
        }
        root.append_child(&container);
        let after = scope.create_element("button");
        after.set_attribute("style", "width: 80px; height: 24px");
        root.append_child(&after);
        *slot_in.borrow_mut() = Some((
            container.node_id().0,
            before.node_id().0,
            after.node_id().0,
            handle,
        ));
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let (container, before, after, handle) = slot.borrow_mut().take().expect("captured at mount");
    handle.set_read_only(read_only);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    Page {
        app,
        container,
        before,
        after,
        handle,
    }
}

fn ev(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
}

fn key(app: &mut RinchApp, key: KeyCode, text: Option<&str>, shift: bool) {
    let modifiers = Modifiers {
        shift,
        ..Default::default()
    };
    ev(
        app,
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: text.map(str::to_string),
            modifiers,
            repeat: KeyRepeat::Fresh,
        },
    );
    ev(
        app,
        PlatformEvent::KeyUp {
            key,
            logical_key: None,
            modifiers,
        },
    );
}

fn tab(app: &mut RinchApp, shift: bool) {
    key(app, KeyCode::Tab, Some("\t"), shift);
}

#[test]
fn tab_reaches_an_editable_editor_with_no_tabindex() {
    let mut p = page(None, false);
    tab(&mut p.app, false);
    assert_eq!(
        p.app.focus_target,
        FocusTarget::Node(p.before),
        "precondition"
    );
    tab(&mut p.app, false);
    assert_eq!(
        p.app.focus_target,
        FocusTarget::Editor(p.container),
        "Chrome: an editable contenteditable is the next stop"
    );
    // The editor has the keyboard: a character goes into it.
    let before = p.handle.doc().content_size();
    key(&mut p.app, KeyCode::KeyX, Some("x"), false);
    assert_eq!(p.handle.doc().content_size(), before + 1, "the x was typed");
    // And it lets go of Tab for the next stop.
    tab(&mut p.app, false);
    assert_eq!(p.app.focus_target, FocusTarget::Node(p.after));
}

#[test]
fn shift_tab_reaches_an_editable_editor_with_no_tabindex() {
    let mut p = page(None, false);
    tab(&mut p.app, true);
    assert_eq!(
        p.app.focus_target,
        FocusTarget::Node(p.after),
        "precondition: Shift+Tab from nothing goes to the last stop"
    );
    tab(&mut p.app, true);
    assert_eq!(p.app.focus_target, FocusTarget::Editor(p.container));
    tab(&mut p.app, true);
    assert_eq!(p.app.focus_target, FocusTarget::Node(p.before));
}

/// Chrome: a non-editable element is no stop without a `tabindex`.
#[test]
fn a_read_only_editor_with_no_tabindex_is_no_tab_stop() {
    let mut p = page(None, true);
    tab(&mut p.app, false);
    assert_eq!(
        p.app.focus_target,
        FocusTarget::Node(p.before),
        "precondition"
    );
    tab(&mut p.app, false);
    assert_eq!(p.app.focus_target, FocusTarget::Node(p.after));
    // Switched editable again, it is a stop again: the answer is read at
    // each Tab, not at mount.
    p.handle.set_read_only(false);
    tab(&mut p.app, true);
    assert_eq!(p.app.focus_target, FocusTarget::Editor(p.container));
}

/// An explicit `tabindex` wins, as on a `contenteditable`: `-1` takes an
/// editable editor out of the order, `0` keeps a read-only one in it.
#[test]
fn an_explicit_tabindex_wins_over_the_implied_one() {
    let mut p = page(Some("-1"), false);
    tab(&mut p.app, false);
    tab(&mut p.app, false);
    assert_eq!(
        p.app.focus_target,
        FocusTarget::Node(p.after),
        "tabindex=-1: not tabbable"
    );

    let mut p = page(Some("0"), true);
    tab(&mut p.app, false);
    tab(&mut p.app, false);
    assert_eq!(
        p.app.focus_target,
        FocusTarget::Editor(p.container),
        "tabindex=0 on a read-only editor: a stop"
    );
}

/// A positive `tabindex` orders the editor before the `0` stops, which also
/// shows the implied stop sits at `0`: without one the editor comes in tree
/// order, after `before`.
#[test]
fn a_positive_tabindex_orders_the_editor_first() {
    let mut p = page(Some("1"), false);
    tab(&mut p.app, false);
    assert_eq!(p.app.focus_target, FocusTarget::Editor(p.container));
    tab(&mut p.app, false);
    assert_eq!(p.app.focus_target, FocusTarget::Node(p.before));
}
