//! An editor's unfinished IME composition ends as a commit into the document it
//! was begun in, whatever ends it, as in a browser (`compositionend` before the
//! press, the blur) and as the `<input>` teardown already does. It used to be
//! dropped, and an input method that committed late wrote the text into whatever
//! the focused editor held by then.

use super::*;
use rinch_core::events::{InputCallback, register_handler, register_input_handler};
use rinch_editor_core::{Pos, Selection};
use std::cell::{Cell, RefCell};

const VP: (u32, u32) = (800, 600);
const TEXT: &str = "ちゅう";

struct Page {
    app: RinchApp,
    a: crate::editor::EditorHandle,
    a_id: u64,
    b: crate::editor::EditorHandle,
    b_id: u64,
    input: u64,
    row: NodeHandle,
    /// What a press on the row runs.
    on_row: Rc<RefCell<Box<dyn Fn()>>>,
    /// A's first line at each of its `on_change`s.
    changes: Rc<RefCell<Vec<String>>>,
}

fn editor(html: &str) -> crate::editor::EditorHandle {
    let handle = crate::editor::create_editor();
    assert!(handle.load_html(html));
    handle
}

/// A row that takes no focus (0..30), an `<input>` (30..60) and two editors
/// (60..180, 180..300), editor A focused with its caret after "one".
fn page() -> Page {
    let a = editor("<p>one</p><p>two</p>");
    let b = editor("<p>other</p>");
    let on_row: Rc<RefCell<Box<dyn Fn()>>> = Rc::new(RefCell::new(Box::new(|| {})));
    let changes: Rc<RefCell<Vec<String>>> = Rc::default();
    let (a_seen, seen) = (a.clone(), changes.clone());
    a.on_change(move || seen.borrow_mut().push(line(&a_seen, 0)));
    let run = on_row.clone();
    let press = register_handler(Rc::new(move || (run.borrow())()));
    let oninput = register_input_handler(InputCallback::new(|_| {}));
    let row_made: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
    let row_out = row_made.clone();
    let ids: Rc<Cell<(u64, u64, u64)>> = Rc::default();
    let (a_in, b_in, ids_in) = (a.clone(), b.clone(), ids.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 800px; height: 600px");
        let row = scope.create_element("div");
        row.set_attribute("style", "width: 400px; height: 30px");
        row.set_attribute("data-rid", &press.0.to_string());
        root.append_child(&row);
        *row_out.borrow_mut() = Some(row);
        let input = scope.create_element("input");
        input.set_attribute(
            "style",
            "display: block; box-sizing: border-box; width: 200px; height: 30px",
        );
        input.set_attribute("data-oninput", &oninput.0.to_string());
        root.append_child(&input);
        let style = "width: 400px; height: 120px; font-size: 16px; line-height: 24px; \
                     font-family: sans-serif";
        let ea = a_in.mount(scope);
        ea.set_attribute("style", style);
        root.append_child(&ea);
        let eb = b_in.mount(scope);
        eb.set_attribute("style", style);
        root.append_child(&eb);
        ids_in.set((ea.node_id().0, eb.node_id().0, input.node_id().0));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (a_id, b_id, input) = ids.get();
    let row = row_made.borrow_mut().take().unwrap();
    let mut p = Page {
        app,
        row,
        a,
        a_id,
        b,
        b_id,
        input,
        on_row,
        changes,
    };
    p.a.focus();
    idle(&mut p.app);
    assert_eq!(p.app.focus_target, FocusTarget::Editor(p.a_id), "control");
    p.a.set_selection(Selection::cursor(Pos(4)));
    p
}

/// [`page`], with [`TEXT`] being composed in A.
fn composing() -> Page {
    let mut p = page();
    ime(&mut p.app, preedit(TEXT));
    assert!(p.a.is_composing(), "control");
    assert_eq!(line(&p.a, 0), "one", "control: not in the document yet");
    p
}

fn ev(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
}

fn ime(app: &mut RinchApp, event: ImeEvent) {
    ev(app, PlatformEvent::Ime(event));
}

fn preedit(text: &str) -> ImeEvent {
    ImeEvent::Preedit {
        text: text.into(),
        cursor: None,
    }
}

fn idle(app: &mut RinchApp) {
    for _ in 0..4 {
        ev(app, PlatformEvent::AboutToWait);
    }
}

fn press(app: &mut RinchApp, x: f32, y: f32) {
    let button = MouseButton::Left;
    ev(app, PlatformEvent::MouseMove { x, y });
    ev(app, PlatformEvent::MouseDown { x, y, button });
    ev(app, PlatformEvent::MouseUp { x, y, button });
}

fn type_key(app: &mut RinchApp, text: &str) {
    ev(
        app,
        PlatformEvent::KeyDown {
            key: KeyCode::KeyX,
            logical_key: Some(text.into()),
            text: Some(text.into()),
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Fresh,
        },
    );
}

fn line(handle: &crate::editor::EditorHandle, i: usize) -> String {
    let doc = handle.doc();
    let block = doc.child(i);
    (0..block.child_count())
        .filter_map(|j| block.child(j).text().map(str::to_string))
        .collect()
}

/// The reported case: a press that takes no focus opens another document in the
/// same editor. The text is in the first one before the handler runs, and what the
/// input method still sends reaches the second in no form.
#[test]
fn a_press_that_loads_another_document_leaves_the_text_in_the_first() {
    let mut p = composing();
    let left: Rc<RefCell<String>> = Rc::default();
    let (a, saved) = (p.a.clone(), left.clone());
    *p.on_row.borrow_mut() = Box::new(move || {
        *saved.borrow_mut() = line(&a, 0);
        assert!(a.load_html("<p>second</p>"));
    });
    press(&mut p.app, 10.0, 10.0);
    assert_eq!(*left.borrow(), format!("one{TEXT}"));
    assert_eq!(p.app.focus_target, FocusTarget::Editor(p.a_id), "control");
    // What an input method commits as it is reset, already on its way.
    ime(&mut p.app, preedit(""));
    ime(&mut p.app, ImeEvent::Commit(TEXT.into()));
    assert_eq!(line(&p.a, 0), "second");
    assert!(!p.a.is_composing());
}

/// The press is on what the user saw, whatever the app does as it hears of the
/// text (one that hides its side bar at the first edit): the committed text must not
/// cost them the press.
#[test]
fn a_press_on_something_the_edit_hides_still_lands() {
    let mut p = composing();
    let row = p.row.clone();
    p.a.on_change(move || row.set_attribute("style", "display: none"));
    let pressed = Rc::new(Cell::new(false));
    let hit = pressed.clone();
    *p.on_row.borrow_mut() = Box::new(move || hit.set(true));
    press(&mut p.app, 10.0, 10.0);
    assert_eq!(line(&p.a, 0), format!("one{TEXT}"));
    assert!(pressed.get());
}

/// The other half: a press inside the text goes to the character pressed, though
/// the app moves the text as it hears of the edit, and the pointer, still where it
/// was, selects nothing from there.
#[test]
fn a_press_in_text_the_edit_moves_goes_to_what_was_pressed() {
    for shift in ["0px", "150px"] {
        let mut p = composing();
        let row = p.row.clone();
        p.a.on_change(move || {
            row.set_attribute(
                "style",
                &format!("width: 400px; height: 30px; margin-bottom: {shift}"),
            )
        });
        // The start of "two", the second line.
        let (x, y) = (0.5, 60.0 + 36.0);
        let y = p
            .app
            .editor_caret_point(&p.a, Pos(6))
            .map_or(y, |(_, y, h)| y + h / 2.0);
        let button = MouseButton::Left;
        ev(&mut p.app, PlatformEvent::MouseMove { x, y });
        ev(&mut p.app, PlatformEvent::MouseDown { x, y, button });
        if shift != "0px" {
            ev(&mut p.app, PlatformEvent::MouseMove { x: x + 1.0, y });
        }
        ev(
            &mut p.app,
            PlatformEvent::MouseUp {
                x: x + 1.0,
                y,
                button,
            },
        );
        assert!(p.a.selection().is_empty(), "{shift}");
        type_key(&mut p.app, "x");
        assert_eq!(line(&p.a, 0), format!("one{TEXT}"), "{shift}");
        assert_eq!(line(&p.a, 1), "xtwo", "{shift}");
    }
}

#[test]
fn a_press_in_the_same_text_keeps_it_and_typing_goes_on_there() {
    let mut p = composing();
    press(&mut p.app, 0.5, 60.0 + 24.0 + 40.0);
    idle(&mut p.app);
    assert_eq!(line(&p.a, 0), format!("one{TEXT}"));
    type_key(&mut p.app, "x");
    assert_eq!(line(&p.a, 0), format!("one{TEXT}"), "typed where pressed");
    assert!(line(&p.a, 1).contains('x'));
    assert_eq!(
        p.changes.borrow().first().map(String::as_str),
        Some(format!("one{TEXT}").as_str()),
        "the app hears of it as of any edit"
    );
}

#[test]
fn focus_moving_to_another_editor_or_field_keeps_it_out_of_there() {
    for to_input in [false, true] {
        let mut p = composing();
        if to_input {
            rinch_core::request_focus(p.app.doc_key(), p.input);
        } else {
            p.b.focus();
        }
        idle(&mut p.app);
        let expected = if to_input {
            FocusTarget::Input(p.input)
        } else {
            FocusTarget::Editor(p.b_id)
        };
        assert_eq!(p.app.focus_target, expected, "control");
        assert_eq!(line(&p.a, 0), format!("one{TEXT}"));
        ime(&mut p.app, ImeEvent::Commit(TEXT.into()));
        assert_eq!(line(&p.b, 0), "other");
        assert_eq!(p.app.focused_input_value, "");
        assert_eq!(line(&p.a, 0), format!("one{TEXT}"), "once");
    }
}

#[test]
fn blur_keeps_it() {
    let mut p = composing();
    p.a.blur();
    idle(&mut p.app);
    assert_eq!(p.app.focus_target, FocusTarget::None);
    assert_eq!(line(&p.a, 0), format!("one{TEXT}"));
    assert!(!p.a.is_composing());
}

/// The window losing the keyboard, in either order with the input method's own end
/// (Wayland sends `leave` for the two separately).
#[test]
fn the_window_losing_the_keyboard_keeps_it_once() {
    for ime_first in [false, true] {
        let mut p = composing();
        if ime_first {
            ime(&mut p.app, ImeEvent::Disabled);
        }
        ev(&mut p.app, PlatformEvent::WindowFocus(false));
        ime(&mut p.app, ImeEvent::Disabled);
        assert_eq!(line(&p.a, 0), format!("one{TEXT}"));
        ev(&mut p.app, PlatformEvent::WindowFocus(true));
        ime(&mut p.app, ImeEvent::Enabled);
        ime(&mut p.app, ImeEvent::Commit(TEXT.into()));
        assert_eq!(line(&p.a, 0), format!("one{TEXT}"), "{ime_first}");
    }
}

#[test]
fn closing_the_window_keeps_it_before_the_app_is_asked() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let mut p = composing();
    let (told, told_first) = (Arc::new(AtomicBool::new(false)), Arc::default());
    let heard = told.clone();
    p.a.on_change(move || heard.store(true, SeqCst));
    let record: Arc<AtomicBool> = Arc::clone(&told_first);
    p.app.window_props = Some(rinch_core::element::WindowProps {
        on_close_requested: Some(Arc::new(move || {
            record.store(told.load(SeqCst), SeqCst);
            true
        })),
        ..Default::default()
    });
    ev(&mut p.app, PlatformEvent::CloseRequested);
    assert_eq!(line(&p.a, 0), format!("one{TEXT}"));
    assert!(told_first.load(SeqCst), "written before the app is asked");
}

/// Control: a composition the user cancels, or commits, is untouched by any of it.
#[test]
fn cancelled_and_committed_compositions_are_as_before() {
    let mut p = composing();
    ime(&mut p.app, preedit(""));
    press(&mut p.app, 10.0, 10.0);
    assert_eq!(line(&p.a, 0), "one", "cancelled: nothing is written");
    let mut p = composing();
    ime(&mut p.app, preedit(""));
    ime(&mut p.app, ImeEvent::Commit("中".into()));
    press(&mut p.app, 10.0, 10.0);
    assert_eq!(line(&p.a, 0), "one中");
}

/// The input method still believes it is composing, so it is switched off and on
/// again, once; a commit it makes of its own accord afterwards is typing.
#[test]
fn the_input_method_is_restarted_once_and_what_it_composes_next_is_kept() {
    let mut p = composing();
    let mut applied = p.app.ime_state();
    assert!(applied.enabled, "control");
    assert!(
        !p.app.take_ime_restart(),
        "control: composing asks for none"
    );
    press(&mut p.app, 10.0, 10.0);
    assert!(p.app.take_ime_restart());
    assert!(!p.app.take_ime_restart(), "once");
    let desired = p.app.ime_state();
    assert_eq!(applied.restart_to(desired), Some(ImeChange::Disable));
    assert!(matches!(
        applied.change_to(desired),
        Some(ImeChange::Enable { .. })
    ));

    // The same word composed again, straight away.
    ime(&mut p.app, preedit(TEXT));
    ime(&mut p.app, preedit(""));
    ime(&mut p.app, ImeEvent::Commit(TEXT.into()));
    assert_eq!(line(&p.a, 0), format!("one{TEXT}{TEXT}"));
}

/// An app that reads the document from a handler finishes it itself.
#[test]
fn an_app_finishing_it_from_a_key_handler_is_not_written_twice() {
    let mut p = composing();
    assert!(p.a.finish_composition());
    assert_eq!(line(&p.a, 0), format!("one{TEXT}"));
    assert!(p.a.load_html("<p>second</p>"));
    ime(&mut p.app, ImeEvent::Commit(TEXT.into()));
    assert_eq!(line(&p.a, 0), "second");
    ime(&mut p.app, ImeEvent::Commit(TEXT.into()));
    assert!(line(&p.a, 0).contains(TEXT), "only one is the late one");
}

/// An app can tell the user going on typing from the runtime writing out what they
/// left.
#[test]
fn an_edit_that_ends_a_composition_says_whether_the_user_left() {
    let left_by = |act: fn(&mut Page)| {
        let mut p = composing();
        let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
        let heard = seen.clone();
        p.a.on_change(move || heard.borrow_mut().push(crate::editor::composition_left()));
        act(&mut p);
        idle(&mut p.app);
        type_key(&mut p.app, "x");
        assert!(!crate::editor::composition_left());
        seen.take()
    };
    assert_eq!(left_by(|p| press(&mut p.app, 10.0, 10.0)), [true, false]);
    assert_eq!(left_by(|p| press(&mut p.app, 0.5, 70.0)), [false, false]);
    assert_eq!(left_by(|p| p.b.focus()), [true]);
    assert_eq!(
        left_by(|p| {
            p.a.finish_composition();
        }),
        [false, false]
    );
}
