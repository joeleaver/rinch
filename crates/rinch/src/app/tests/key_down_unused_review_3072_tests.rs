//! `RinchApp::key_down_unused` (#3062, PR #3072's review): a key is reported
//! used only when rinch did something with it.
//!
//! Two halves. The default actions (`handle_unclaimed_key_fallback`): Tab,
//! the caret keys and Enter used to be reported used whatever they did, so an
//! embedding host never got the arrows or Enter back with nothing focused.
//! And the focus arbiter's arms that end a key early: a `<select>` popup, a
//! focused editor that was unmounted, a focused `RenderSurface` (which uses a
//! key only by claiming it with `set_key_handler`).
//!
//! Each "used" case is paired with an "unused" one, so a flag stuck at either
//! answer fails one of the pair.

use super::key_down_unused_3062_tests::{VP, mount, press, press_with};
use super::*;
use rinch_macros::rsx;
use std::cell::Cell;

/// Press `key` with the given repeat answer and no text; answers
/// `key_down_unused` after the press. No release follows.
fn press_repeat(app: &mut RinchApp, key: KeyCode, repeat: KeyRepeat) -> bool {
    app.handle_event(
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: None,
            modifiers: Modifiers::default(),
            repeat,
        },
        VP,
        1.0,
    );
    app.key_down_unused()
}

fn mount_app(f: impl Fn(&mut RenderScope) -> NodeHandle + 'static) -> RinchApp {
    let mut app = RinchApp::new(f);
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    app
}

/// Focus `node` through the arbiter, as a script's `focus()` does.
fn focus(app: &mut RinchApp, node: &NodeHandle) {
    node.focus();
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
}

/// A document with nothing focusable and nothing to scroll.
fn mount_inert() -> RinchApp {
    mount_app(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let text = scope.create_text("nothing to focus");
        root.append_child(&text);
        root
    })
}

// ── The default actions ──────────────────────────────────────────────

/// With nothing focused, nothing focusable and nothing to scroll, the arrows,
/// Home, Enter, Backspace and Tab do nothing, so a host may use them.
#[test]
fn keys_with_nothing_to_act_on_are_unused() {
    let mut app = mount_inert();
    for key in [
        KeyCode::ArrowLeft,
        KeyCode::ArrowDown,
        KeyCode::Home,
        KeyCode::Backspace,
        KeyCode::Enter,
        KeyCode::Tab,
    ] {
        assert!(press(&mut app, key, None), "{key:?} did nothing: unused");
    }
    assert_eq!(app.focus_target, FocusTarget::None);
}

/// Tab with a focusable target moves the focus: used. Paired with the inert
/// document's Tab above.
#[test]
fn tab_that_moves_the_focus_is_used() {
    let mut f = mount();
    assert!(!f.press(KeyCode::Tab, None));
    assert!(matches!(f.app.focus_target, FocusTarget::Input(_)));
}

/// A focused text field takes its caret keys, at the edge of its value too:
/// the field owns them. The same ArrowLeft with nothing focused is unused.
#[test]
fn a_caret_key_in_a_focused_field_is_used() {
    let mut f = mount();
    assert!(f.press(KeyCode::ArrowLeft, None), "no field: unused");
    f.focus_input();
    f.press(KeyCode::KeyA, Some("a"));
    assert!(!f.press(KeyCode::ArrowLeft, None), "caret moved");
    assert!(
        !f.press(KeyCode::ArrowLeft, None),
        "at the start: still the field's"
    );
    assert!(!f.press(KeyCode::Delete, None), "deleted the a");
}

/// Enter in a field commits only through a handler: a field with `onsubmit`
/// uses it, one with only `oninput` does nothing with it.
#[test]
fn enter_in_a_field_is_used_only_when_it_submits() {
    let mut f = mount();
    f.focus_input();
    f.press(KeyCode::KeyA, Some("a"));
    assert!(f.press(KeyCode::Enter, None), "no change or submit handler");

    let submitted = Rc::new(Cell::new(0));
    let submitted_in = submitted.clone();
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let mut app = mount_app(move |__scope: &mut RenderScope| {
        let submitted_in = submitted_in.clone();
        let root = rsx! {
            div {
                input {
                    oninput: move |_v: String| {},
                    onsubmit: move || submitted_in.set(submitted_in.get() + 1),
                }
            }
        };
        *slot_in.borrow_mut() = Some(root.children()[0].clone());
        root
    });
    let input = slot.borrow_mut().take().expect("input");
    focus(&mut app, &input);
    assert!(!press(&mut app, KeyCode::Enter, None), "submitted");
    assert_eq!(submitted.get(), 1);
}

/// A focused scroller with room to scroll takes ArrowDown (#2977's keyboard
/// scroll); the inert document's ArrowDown above is unused.
#[test]
fn an_arrow_that_scrolls_is_used() {
    let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let mut app = mount_app(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let s = scope.create_element("div");
        s.set_attribute("tabindex", "0");
        s.set_attribute("style", "width: 200px; height: 100px; overflow-y: auto");
        let inner = scope.create_element("div");
        inner.set_attribute("style", "height: 1000px");
        s.append_child(&inner);
        root.append_child(&s);
        *slot_in.borrow_mut() = Some(s);
        root
    });
    let scroller = slot.borrow_mut().take().expect("scroller");
    focus(&mut app, &scroller);
    assert!(matches!(app.focus_target, FocusTarget::Node(_)));
    assert!(!press(&mut app, KeyCode::ArrowDown, None), "scrolled");
}

/// Enter and Space on a focused node are used when they click something
/// (#3075): a button's handler, or one above it, runs. A node with nothing to
/// click, and a disabled button inside a card that has a handler, leave them.
///
/// A handler runs once per physical press (#228), but the auto-repeats of a
/// press rinch used are its too, until the release, even once the handler has
/// moved the focus away: a host must not give its game that Enter.
#[test]
fn enter_and_space_on_a_focused_node_are_used_only_when_they_click() {
    for (id, clicks_something) in [
        ("button", true),
        ("in-card", true),
        ("inert", false),
        ("bare-button", false),
    ] {
        for key in [KeyCode::Enter, KeyCode::Space] {
            let clicks = Rc::new(Cell::new(0));
            let clicks_in = clicks.clone();
            let slot: Rc<RefCell<Vec<NodeHandle>>> = Rc::default();
            let slot_in = slot.clone();
            let mut app = mount_app(move |__scope: &mut RenderScope| {
                let (one, two) = (clicks_in.clone(), clicks_in.clone());
                let root = rsx! {
                    div {
                        button { id: "button", onclick: move || one.set(one.get() + 1), "go" }
                        div { id: "inert", tabindex: "0", "nothing" }
                        button { id: "bare-button", "nothing" }
                        div { onclick: move || two.set(two.get() + 1),
                            div { id: "in-card", tabindex: "0", "card" }
                        }
                    }
                };
                let children = root.children();
                *slot_in.borrow_mut() = vec![
                    children[0].clone(),
                    children[1].clone(),
                    children[2].clone(),
                    children[3].children()[0].clone(),
                ];
                root
            });
            let node = slot
                .borrow()
                .iter()
                .find(|n| n.get_attribute("id").as_deref() == Some(id))
                .cloned()
                .expect("the node");
            focus(&mut app, &node);
            assert!(matches!(app.focus_target, FocusTarget::Node(_)), "{id}");
            let case = format!("{key:?} on {id}");
            let unused = press_repeat(&mut app, key, KeyRepeat::Fresh);
            assert_eq!(unused, !clicks_something, "{case}");
            assert_eq!(clicks.get(), i32::from(clicks_something), "{case}");
            app.set_focus_target(FocusTarget::None);
            let unused = press_repeat(&mut app, key, KeyRepeat::Repeat);
            assert_eq!(unused, !clicks_something, "{case}, repeated");
            assert_eq!(clicks.get(), i32::from(clicks_something), "{case}");
            // The next press is judged afresh, its release seen or not.
            assert!(press_repeat(&mut app, key, KeyRepeat::Fresh), "{case}");
            assert!(press_repeat(&mut app, key, KeyRepeat::Repeat), "{case}");
        }
    }
}

/// The clipboard, select-all and undo chords (#3075). A focused field owns
/// them. With none, Chrome 159's copy, cut and paste with nothing selected do
/// nothing, and rinch's do too: unused, except copy and select-all where there
/// is selected read-only text.
#[test]
fn a_chord_is_used_by_a_field_or_by_selected_text() {
    let ctrl = Modifiers {
        ctrl: true,
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    let chords = [
        KeyCode::KeyA,
        KeyCode::KeyC,
        KeyCode::KeyX,
        KeyCode::KeyV,
        KeyCode::KeyZ,
        KeyCode::KeyY,
    ];
    #[cfg(feature = "clipboard")]
    let _clipboard = super::text_context_menu_tests::clipboard_lock();
    let mut f = mount();
    f.app.text_keymap = TextKeymap::Standard;
    for key in chords {
        assert!(press_with(&mut f.app, key, None, ctrl), "{key:?}: no field");
    }
    f.focus_input();
    for key in chords {
        assert!(
            !press_with(&mut f.app, key, None, ctrl),
            "{key:?}: the empty field's"
        );
    }

    use super::text_selection_across_tests as selection;
    let mut app = selection::mount(
        selection::THREE,
        "user-select: text; font: 16px/20px sans-serif; width: 600px",
    );
    app.text_keymap = TextKeymap::Standard;
    let (from, to) = (selection::at(&app, "a", 0.0), selection::at(&app, "b", 0.5));
    selection::press(&mut app, from);
    selection::drag(&mut app, to);
    selection::release(&mut app, to);
    assert!(app.text_selection_text().is_some());
    for key in chords {
        let copied = key == KeyCode::KeyC && cfg!(feature = "clipboard");
        let used = key == KeyCode::KeyA || copied;
        assert_eq!(!press_with(&mut app, key, None, ctrl), used, "{key:?}");
    }
}

/// Tab in an open `trap_focus` overlay with nothing to focus goes nowhere, but
/// the overlay kept it (#3075); the same document without the trap has no use
/// for it (`keys_with_nothing_to_act_on_are_unused`).
#[test]
fn tab_in_an_empty_focus_trap_is_used() {
    let mut app = mount_app(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("data-trap-focus", "true");
        root.set_attribute("style", "width: 100px; height: 100px");
        root
    });
    assert!(!press(&mut app, KeyCode::Tab, None));
    assert_eq!(app.focus_target, FocusTarget::None);
}

/// Enter in a `<textarea>` breaks the line; a read-only one refuses it, and
/// has no use for the key (#3075).
#[test]
fn enter_in_a_textarea_is_used_unless_it_is_read_only() {
    for read_only in [false, true] {
        let slot: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
        let slot_in = slot.clone();
        let mut app = mount_app(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let area = scope.create_element("textarea");
            if read_only {
                area.set_attribute("readonly", "");
            }
            root.append_child(&area);
            *slot_in.borrow_mut() = Some(area);
            root
        });
        let area = slot.borrow_mut().take().expect("textarea");
        focus(&mut app, &area);
        assert!(matches!(app.focus_target, FocusTarget::Input(_)));
        assert_eq!(press(&mut app, KeyCode::Enter, None), read_only);
        let breaks = app.focused_input_value.matches('\n').count();
        assert_eq!(breaks, usize::from(!read_only));
    }
}

// ── The arbiter's arms ───────────────────────────────────────────────

/// An open `<select>` popup owns every key: used, Escape included (it closes
/// the popup, as Back does on Android). A `<select>` claim with no popup open
/// has no use for the key.
#[test]
fn the_select_arm_uses_keys_only_with_its_popup_open() {
    let ids = Rc::new(Cell::new(0u64));
    let ids_in = ids.clone();
    let mut app = mount_app(move |scope: &mut RenderScope| {
        let select = scope.create_element("select");
        for v in ["a", "b"] {
            let o = scope.create_element("option");
            o.set_attribute("value", v);
            let t = scope.create_text(v);
            o.append_child(&t);
            select.append_child(&o);
        }
        ids_in.set(select.node_id().0);
        select
    });
    let select = ids.get();
    app.open_select_popup(select, VP.0 as f32, VP.1 as f32);
    assert_eq!(app.focus_target, FocusTarget::Select(select));
    assert!(
        !press(&mut app, KeyCode::ArrowDown, None),
        "highlight moved"
    );
    assert!(!press(&mut app, KeyCode::Escape, None), "popup closed");
    assert!(app.open_select.is_none());

    app.focus_target = FocusTarget::Select(select);
    assert!(press(&mut app, KeyCode::Escape, None), "no popup: unused");
}

/// A focused editor unmounted from under its claim: the key is dropped with
/// the stale claim, unused, and the next key reaches the defaults (Tab moves
/// to the field: used).
#[test]
#[cfg(feature = "windowing")]
fn the_unmounted_editor_arm_reports_the_key_unused() {
    let mut f = mount();
    f.app.focus_target = FocusTarget::Editor(u64::MAX - 1);
    assert!(f.press(KeyCode::Escape, None), "stale editor: unused");
    assert_eq!(
        f.app.focus_target,
        FocusTarget::None,
        "the claim is dropped"
    );
    assert!(!f.press(KeyCode::Tab, None), "Tab now moves the focus");
}

/// A focused `RenderSurface` uses a key only by claiming it with
/// `set_key_handler`: its event handler hears every key, but Escape the key
/// handler does not claim is unused (so Android's Back still goes back), and
/// a claimed one is used.
#[test]
fn a_surface_uses_a_key_only_by_claiming_it() {
    use crate::render_surface::{RenderSurface, SurfaceEvent, create_render_surface};
    use rinch_core::Component;

    let surface = create_render_surface();
    let mounted = surface.clone();
    let mut app = mount_app(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let child = RenderSurface {
            surface: Some(mounted.clone()),
            ..Default::default()
        }
        .render(scope, &[]);
        root.append_child(&child);
        root
    });
    app.focus_target = FocusTarget::Surface(surface.id());
    let heard = Rc::new(Cell::new(0));
    let heard_in = heard.clone();
    surface.set_event_handler(move |event| {
        if matches!(event, SurfaceEvent::KeyDown(_)) {
            heard_in.set(heard_in.get() + 1);
        }
    });

    assert!(press(&mut app, KeyCode::Escape, None), "heard, not claimed");
    assert_eq!(heard.get(), 1);

    surface.set_key_handler(|k| k.code == "Escape");
    assert!(!press(&mut app, KeyCode::Escape, None), "claimed");
    assert_eq!(heard.get(), 2);
}

/// A read-only editor lets Tab go (#833): used when it moves the focus, unused
/// with nowhere to go (#3075). An editable one's Tab, with no list to nest and
/// nothing else to focus, is the same.
#[test]
#[cfg(feature = "windowing")]
fn tab_in_a_read_only_editor_is_used_only_when_it_moves_the_focus() {
    for with_button in [true, false] {
        let handle = crate::editor::create_editor();
        assert!(handle.load_html("<p>hello</p>"));
        let handle_in = handle.clone();
        let mut app = mount_app(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.append_child(&handle_in.mount(scope));
            if with_button {
                let button = scope.create_element("button");
                button.set_attribute("style", "width: 80px; height: 24px");
                root.append_child(&button);
            }
            root
        });
        handle.focus();
        app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
        handle.set_read_only(true);
        assert!(matches!(app.focus_target, FocusTarget::Editor(_)));
        assert_eq!(!press(&mut app, KeyCode::Tab, None), with_button);
    }
}
