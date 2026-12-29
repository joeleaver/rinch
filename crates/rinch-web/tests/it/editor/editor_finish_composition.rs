//! `EditorHandle::finish_composition` in a browser: the hidden field is blurred and
//! focused again, the browser ends the composition as it loses the focus, and the text is
//! in the document when the call returns (#3878).
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- editor::editor_finish_composition::
//! ```
//!
//! A page cannot start a composition the browser believes in, so its half is played here:
//! on losing the focus the field gets the text and a `compositionend`.

use crate::page_frame::page_test;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use rinch_editor_core::serialize::node_to_html;
use rinch_editor_core::{Pos, Selection};
use rinch_web::{EditorHandle, RootHandle, create_editor};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn field() -> web_sys::HtmlTextAreaElement {
    document()
        .query_selector("textarea[data-pm-capture]")
        .unwrap()
        .expect("the capture textarea")
        .dyn_into()
        .unwrap()
}

fn html(handle: &EditorHandle) -> String {
    node_to_html(&handle.doc())
}

fn holds_the_keyboard() -> bool {
    document().active_element().as_deref() == Some(field().as_ref())
}

fn composition(name: &str, data: &str) {
    let init = web_sys::CompositionEventInit::new();
    init.set_bubbles(true);
    init.set_data(data);
    let ev = web_sys::CompositionEvent::new_with_event_init_dict(name, &init).unwrap();
    field().dispatch_event(&ev).unwrap();
}

/// An editor reading "one" with the keyboard and its caret at the end, and how often its
/// `on_change` ran.
fn editor() -> (RootHandle, web_sys::Element, EditorHandle, Rc<Cell<u32>>) {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let handle = create_editor();
    assert!(handle.load_html("<p>one</p>"));
    let changes = Rc::new(Cell::new(0));
    let heard = changes.clone();
    handle.on_change(move || heard.set(heard.get() + 1));
    let mounted = handle.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| mounted.mount(scope),
    );
    handle.focus();
    handle.set_selection(Selection::text(Pos(4), Pos(4)));
    handle.focus();
    assert!(holds_the_keyboard(), "control");
    (root, host, handle, changes)
}

#[page_test]
fn finishing_a_composition_puts_its_text_in_the_document_and_keeps_the_keyboard() {
    let (root, host, handle, changes) = editor();
    composition("compositionstart", "");
    composition("compositionupdate", "two");
    assert!(handle.is_composing(), "control");
    assert!(!html(&handle).contains("two"), "control: in no document");

    let end = Closure::<dyn FnMut()>::new(|| {
        field().set_value("onetwo");
        composition("compositionend", "two");
    });
    let window = web_sys::window().unwrap();
    let listener = end.as_ref().unchecked_ref();
    window
        .add_event_listener_with_callback_and_bool("blur", listener, true)
        .unwrap();
    let finished = handle.finish_composition();
    window
        .remove_event_listener_with_callback_and_bool("blur", listener, true)
        .unwrap();

    assert!(finished);
    assert!(!handle.is_composing());
    assert!(html(&handle).contains("onetwo"), "{}", html(&handle));
    assert_eq!(changes.get(), 1);
    assert!(holds_the_keyboard());

    assert!(!handle.finish_composition(), "once");
    assert_eq!(changes.get(), 1);
    root.unmount();
    host.remove();
}

#[page_test]
fn with_nothing_being_composed_nothing_happens() {
    let (root, host, handle, changes) = editor();
    let blurs = Rc::new(Cell::new(0));
    let heard = blurs.clone();
    let on_blur = Closure::<dyn FnMut()>::new(move || heard.set(heard.get() + 1));
    let field = field();
    field
        .add_event_listener_with_callback("blur", on_blur.as_ref().unchecked_ref())
        .unwrap();
    assert!(!handle.finish_composition());
    field
        .remove_event_listener_with_callback("blur", on_blur.as_ref().unchecked_ref())
        .unwrap();
    assert_eq!((blurs.get(), changes.get()), (0, 0));
    assert!(holds_the_keyboard());
    root.unmount();
    host.remove();
}
