//! An editor after a panic in the app's or a plugin's code (#4004): usable, with the
//! document it had, when the code was working out an edit; not usable when the edit was
//! being stored and shown.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- editor::editor_panic_leftovers_4004::
//! ```

use std::cell::Cell;
use std::rc::Rc;

use crate::page_frame::page_test;
use crate::support::cut::cut;
use crate::support::turn::next_task;
use rinch_core::element::ThemeProviderProps;
use rinch_editor_core::serialize::node_to_html;
use rinch_editor_core::{Command, DecorationSet, EditorState, Plugin, PluginKey, Pos, Selection};
use rinch_web::{EditorHandle, create_editor};

/// Panics where its cell says, once.
struct Faulty(Rc<Cell<&'static str>>);

impl Faulty {
    fn at(&self, place: &'static str) {
        assert!(self.0.get() != place, "the plugin fails in {place}");
    }
}

impl Plugin for Faulty {
    fn key(&self) -> PluginKey {
        PluginKey("test.faulty")
    }

    fn commands(&self) -> Vec<(&'static str, Command)> {
        vec![("fail", Rc::new(|_, _| panic!("in a command")))]
    }

    fn decorations(&self, _: &EditorState) -> DecorationSet {
        self.at("decorations");
        DecorationSet::default()
    }
}

fn mounted(faulty: &Rc<Cell<&'static str>>) -> (web_sys::Element, EditorHandle) {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let editor = create_editor();
    assert!(editor.load_html("<p>one</p>"));
    assert!(editor.add_plugin(Rc::new(Faulty(faulty.clone()))));
    editor.set_selection(Selection::cursor(Pos(1)));
    let handle = editor.clone();
    rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
        handle.mount(scope)
    });
    (host, editor)
}

fn html(editor: &EditorHandle) -> String {
    node_to_html(&editor.doc())
}

fn type_at_start(editor: &EditorHandle, text: &'static str) -> bool {
    editor.update(|state| {
        let mut tr = state.tr();
        tr.insert_text(text).ok()?;
        Some(tr)
    })
}

#[page_test]
async fn an_editor_cut_while_an_edit_was_worked_out_goes_on_as_it_was() {
    let (host, editor) = mounted(&Rc::default());
    let e = editor.clone();
    cut(move || {
        e.update(|state| {
            let mut tr = state.tr();
            tr.insert_text("half ").unwrap();
            panic!("in update");
        });
    });
    next_task().await;
    assert_eq!(html(&editor), "<p>one</p>");
    let e = editor.clone();
    cut(move || {
        e.command("fail");
    });
    next_task().await;
    assert_eq!(html(&editor), "<p>one</p>");

    assert!(type_at_start(&editor, "more than "));
    assert_eq!(html(&editor), "<p>more than one</p>");
    assert!(host.text_content().unwrap().contains("more than one"));
}

/// The edit is stored and may be shown in part, and no peer was told: neither the old
/// document nor the new one is what this editor holds, so it is given to nobody.
#[page_test]
async fn an_editor_cut_while_an_edit_was_stored_stays_unusable() {
    let place = Rc::new(Cell::new(""));
    let (_host, editor) = mounted(&place);
    let (_other_host, other) = mounted(&Rc::default());
    place.set("decorations");
    let e = editor.clone();
    cut(move || {
        type_at_start(&e, "x");
    });
    place.set("");
    next_task().await;
    cut(move || {
        editor.doc();
    });
    next_task().await;
    assert!(type_at_start(&other, "x"), "the page's other editors go on");
}

/// Cut `editor` in the middle of storing an edit.
async fn give_up(editor: &EditorHandle, place: &Cell<&'static str>) {
    place.set("decorations");
    let e = editor.clone();
    cut(move || {
        type_at_start(&e, "x");
    });
    place.set("");
    next_task().await;
}

fn press(key: &str) {
    let init = web_sys::KeyboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_key(key);
    init.set_code(key);
    let event = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init);
    let document = web_sys::window().unwrap().document().unwrap();
    let on = document.active_element().unwrap();
    on.dispatch_event(&event.unwrap()).unwrap();
}

/// The passes over all the page's editors (the carets, the capture field) go by the
/// one that cannot be used, wherever it stands and even if it had the keyboard.
#[page_test]
async fn the_editor_beside_an_unusable_one_can_be_typed_in() {
    let document = web_sys::window().unwrap().document().unwrap();
    for dead_first in [true, false] {
        let place = Rc::new(Cell::new(""));
        let ((host, dead), (other_host, other)) = if dead_first {
            let dead = mounted(&place);
            (dead, mounted(&Rc::default()))
        } else {
            let other = mounted(&Rc::default());
            (mounted(&place), other)
        };
        dead.focus();
        give_up(&dead, &place).await;
        assert!(!dead.is_usable());
        // Its keys go nowhere, and nothing panics.
        let resets = rinch_core::leftovers::resets();
        press("ArrowRight");
        next_task().await;

        other.set_selection(Selection::cursor(Pos(1)));
        other.focus();
        next_task().await;
        let caret = || {
            let caret = other_host.query_selector("[data-pm-caret]").unwrap();
            caret.unwrap().get_bounding_client_rect().left()
        };
        let before = caret();
        press("ArrowRight");
        press("ArrowRight");
        next_task().await;
        assert_eq!(other.selection().head(), Pos(3));
        assert!(caret() > before, "the caret is drawn where it is");
        let capture = document.active_element().unwrap();
        let capture = wasm_bindgen::JsCast::unchecked_into::<web_sys::HtmlTextAreaElement>(capture);
        assert_eq!(capture.value(), "one");
        assert_eq!(capture.selection_start().unwrap(), Some(2));
        assert_eq!(rinch_core::leftovers::resets(), resets, "nothing panicked");
        other.blur();
        host.remove();
        other_host.remove();
    }
}

/// A peer's change that a dead editor cannot take is not lost without a word.
#[cfg(feature = "collaboration")]
#[page_test]
async fn an_unusable_shared_editor_says_that_it_receives_nothing() {
    let place = Rc::new(Cell::new(""));
    let (_host, editor) = mounted(&place);
    let (_peer_host, peer) = mounted(&Rc::default());
    let sent: Rc<std::cell::RefCell<Vec<Vec<u8>>>> = Rc::default();
    let out = sent.clone();
    let snapshot = editor.start_collaboration_host(|_| {}).unwrap();
    let send = move |delta| out.borrow_mut().push(delta);
    peer.start_collaboration_guest(&snapshot, send).unwrap();
    give_up(&editor, &place).await;

    type_at_start(&peer, "y");
    let delta = sent.borrow_mut().pop().unwrap();
    assert!(!editor.collab_receive(&delta));
    assert!(editor.is_collaboration_poisoned());
    let error = editor.collab_take_error().unwrap().to_string();
    assert!(error.contains("the plugin fails in decorations"), "{error}");
    assert!(!peer.is_collaboration_poisoned());
}
