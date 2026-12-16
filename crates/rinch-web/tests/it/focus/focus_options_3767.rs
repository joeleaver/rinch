//! `NodeHandle::focus_with` hands its `FocusOptions` to the browser's
//! `focus(options)` (#3767), so `focusVisible` decides `:focus-visible` the
//! way the browser decides it.
//!
//! A focused text field matches `:focus-visible` in every engine on a plain
//! `focus()`, which is the positive control: `focusVisible: false` must turn
//! that off, and a plain `focus_with(FocusOptions::new())` must not.
//! `focusVisible: true` has no test here: a test page cannot send the
//! trusted click after which a plain script focus would go unringed, so
//! with or without the option the browser would ring it.
//!
//! **Mount through `rinch_web::mount_into`**: without the owner `mount_tree`
//! pushes, component effects are disposed at once.

use crate::page_frame::page_test;
use rinch_core::dom::{FocusOptions, NodeHandle, RenderScope};
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    field: NodeHandle,
    other: NodeHandle,
}

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// A text field `#fo-field` and a button `#fo-other`, whose handles the
/// tests focus.
fn mount() -> Fixture {
    let host = document().create_element("div").unwrap();
    host.set_attribute("style", "width: 300px; margin: 20px")
        .unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let handles: Rc<RefCell<Vec<NodeHandle>>> = Rc::default();
    let sink = handles.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            for (tag, id) in [("input", "fo-field"), ("button", "fo-other")] {
                let el = scope.create_element(tag);
                el.set_attribute("id", id);
                root.append_child(&el);
                sink.borrow_mut().push(el);
            }
            root
        },
    );
    let mut h = handles
        .borrow_mut()
        .drain(..)
        .collect::<Vec<_>>()
        .into_iter();
    let (field, other) = (h.next().unwrap(), h.next().unwrap());
    Fixture {
        root,
        host,
        field,
        other,
    }
}

impl Fixture {
    fn teardown(self) {
        self.root.unmount();
        self.host.remove();
    }
}

/// `(document.activeElement.id, el.matches(':focus-visible'))` for `id`.
fn state(id: &str) -> (String, bool) {
    let el: web_sys::Element = document()
        .get_element_by_id(id)
        .unwrap()
        .dyn_into()
        .unwrap();
    let active = document()
        .active_element()
        .map(|a| a.id())
        .unwrap_or_default();
    (active, el.matches(":focus-visible").unwrap())
}

#[page_test]
fn focus_visible_false_leaves_a_focused_text_field_unringed() {
    let f = mount();
    f.field.focus();
    assert_eq!(
        state("fo-field"),
        ("fo-field".to_owned(), true),
        "positive control: a plain focus() rings a text field"
    );
    f.other.focus();
    f.field.focus_with(FocusOptions::new().focus_visible(false));
    assert_eq!(
        state("fo-field"),
        ("fo-field".to_owned(), false),
        "focusVisible: false reaches the browser"
    );
    f.teardown();
}

#[page_test]
fn options_that_ask_for_nothing_leave_the_browsers_rule() {
    let f = mount();
    f.field.focus_with(FocusOptions::new());
    assert_eq!(state("fo-field"), ("fo-field".to_owned(), true));
    f.teardown();
}
