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
