//! `Decoration::Node` in the browser: the class and the attributes land on the
//! block's own element, an app's sibling rule follows the class, the view's
//! own inline style and the decoration's leave each other standing, and all of
//! it comes off again.

use crate::page_frame::page_test;
use rinch_core::dom::RenderScope;
use rinch_core::element::ThemeProviderProps;
use rinch_editor_core::decoration::{Decoration, DecorationSet};
use rinch_editor_core::{Attrs, EditorState, Plugin, PluginKey, Pos, Selection};
use rinch_web::create_editor;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// Folds what follows the first block, while switched on.
#[derive(Default)]
struct Fold(Cell<bool>);

impl Plugin for Fold {
    fn key(&self) -> PluginKey {
        PluginKey("test.node-decoration")
    }
    fn decorations(&self, state: &EditorState) -> DecorationSet {
        if !self.0.get() {
            return DecorationSet::empty();
        }
        let end = Pos(state.doc.child(0).node_size());
        DecorationSet::new(vec![Decoration::node(Pos(0), end, "folded")])
    }
}

fn element(selector: &str, n: u32) -> web_sys::Element {
    use wasm_bindgen::JsCast;
    document()
        .query_selector_all(selector)
        .unwrap()
        .item(n)
        .unwrap()
        .dyn_into()
        .unwrap()
}

#[page_test]
fn a_node_decorations_class_restyles_the_block_and_its_next_sibling() {
    let style = document().create_element("style").unwrap();
    style.set_text_content(Some("[data-pm-editor] p.folded + p { display: none; }"));
    document().body().unwrap().append_child(&style).unwrap();
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let handle = create_editor();
    let fold = Rc::new(Fold::default());
    assert!(handle.add_plugin(fold.clone()));
    assert!(handle.load_html("<p>one</p><p>two</p>"));
    let mounted = handle.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| mounted.mount(scope),
    );

    let hidden = || {
        element("[data-pm-editor] p", 1)
            .get_bounding_client_rect()
            .height()
            == 0.0
    };
    let class = |n| element("[data-pm-editor] p", n).get_attribute("class");
    let refresh = || assert!(handle.update(|st| Some(st.tr())));

    assert!(!hidden());
    fold.0.set(true);
    refresh();
    assert_eq!(class(0).as_deref(), Some("folded"));
    assert_eq!(class(1), None);
    assert!(hidden());

    // A retag builds the block's element anew.
    handle.set_selection(Selection::cursor(Pos(2)));
    assert!(handle.command("setHeading2"));
    assert_eq!(
        element("[data-pm-editor] h2", 0)
            .get_attribute("class")
            .as_deref(),
        Some("folded")
    );
    assert!(handle.command("setParagraph"));
    assert_eq!(class(0).as_deref(), Some("folded"));

    fold.0.set(false);
    refresh();
    assert_eq!(class(0), None);
    assert!(!hidden());

    root.unmount();
    host.remove();
    style.remove();
}

/// Attributes on the first block, while there are any.
#[derive(Default)]
struct First(RefCell<Attrs>);

impl Plugin for First {
    fn key(&self) -> PluginKey {
        PluginKey("test.node-decoration-attrs")
    }
    fn decorations(&self, state: &EditorState) -> DecorationSet {
        let end = Pos(state.doc.child(0).node_size());
        let attrs = self.0.borrow().clone();
        DecorationSet::new(vec![Decoration::node_with_attrs(Pos(0), end, attrs)])
    }
}

#[page_test]
fn a_node_decorations_attributes_join_the_views_own_and_come_off_again() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let handle = create_editor();
    let first = Rc::new(First::default());
    assert!(handle.add_plugin(first.clone()));
    assert!(handle.load_html("<p>one</p><p>two</p>"));
    let mounted = handle.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| mounted.mount(scope),
    );
    let attr = |name: &str| element("[data-pm-editor] p", 0).get_attribute(name);
    // What the browser makes of the element's style.
    let computed = |property: &str| {
        web_sys::window()
            .unwrap()
            .get_computed_style(&element("[data-pm-editor] p", 0))
            .unwrap()
            .unwrap()
            .get_property_value(property)
            .unwrap()
    };
    let ask = |attrs: Attrs| {
        *first.0.borrow_mut() = attrs;
        assert!(handle.update(|st| Some(st.tr())));
    };

    handle.set_selection(Selection::cursor(Pos(2)));
    assert!(handle.command("setTextAlignRight"));
    assert!(handle.set_block_data_attr("data-role", Some("own")));
    let plain = attr("style");
    ask(Attrs::new()
        .with("style", "text-align: center; color: rgb(1, 2, 3)")
        .with("title", "note")
        .with("data-role", "deco")
        .with("onclick", "window.bad = 1")
        .with("contenteditable", "true"));
    assert_eq!(computed("text-align"), "center");
    assert_eq!(computed("color"), "rgb(1, 2, 3)");
    assert_eq!(attr("title").as_deref(), Some("note"));
    assert_eq!(attr("data-role").as_deref(), Some("deco"));
    assert_eq!(attr("onclick"), None);
    assert_eq!(attr("contenteditable"), None);

    // The view writes its own style under the decoration's.
    assert!(handle.command("indent"));
    assert_eq!(computed("text-align"), "center");
    assert_eq!(computed("color"), "rgb(1, 2, 3)");
    assert_ne!(computed("margin-left"), "0px");
    assert!(handle.command("outdent"));
    assert_eq!(computed("color"), "rgb(1, 2, 3)");

    // Another writer through the CSSOM, which keeps one declaration per
    // property, does not cost the block its own alignment.
    {
        use wasm_bindgen::JsCast;
        let el: web_sys::HtmlElement = element("[data-pm-editor] p", 0).unchecked_into();
        el.style().set_property("width", "50px").unwrap();
        ask(Attrs::new());
        assert_eq!(computed("text-align"), "right");
        assert_eq!(computed("width"), "50px");
        el.style().remove_property("width").unwrap();
    }
    assert_ne!(computed("color"), "rgb(1, 2, 3)");
    assert_eq!(attr("title"), None);
    assert_eq!(attr("data-role").as_deref(), Some("own"));

    // Untouched by others, the attribute is back to the letter.
    let now = attr("style");
    ask(Attrs::new().with("style", "color: red"));
    assert_ne!(attr("style"), now);
    ask(Attrs::new());
    assert_eq!(attr("style"), now);
    assert_eq!(
        now.map(|s| s.trim_end_matches(';').to_string()),
        plain.map(|s| s.trim_end_matches(';').to_string())
    );

    root.unmount();
    host.remove();
}
