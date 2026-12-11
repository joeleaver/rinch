//! #3342: `TestApp` sends the keyboard's context-menu keys. The menu key
//! (`"ContextMenu"`) and Shift+F10 send `contextmenu` to the focused
//! element; in a text field with no handler they open the built-in text
//! menu, as a right click there does.

use rinch::prelude::*;
use rinch::testing::TestApp;
use std::cell::Cell;
use std::rc::Rc;

fn mount(hits: Rc<Cell<u32>>) -> TestApp {
    TestApp::mount(move |__scope: &mut RenderScope| {
        let hits = hits.clone();
        rsx! {
            div {
                div {
                    id: "target",
                    tabindex: "0",
                    style: "width: 200px; height: 40px",
                    oncontextmenu: move || hits.set(hits.get() + 1),
                }
                input { id: "field", value: "hello" }
            }
        }
    })
}

#[test]
fn the_menu_key_and_shift_f10_reach_the_focused_elements_handler() {
    let hits = Rc::new(Cell::new(0));
    let mut t = mount(hits.clone());
    t.focus("#target");

    t.press_key("ContextMenu");
    assert_eq!(hits.get(), 1);

    t.set_modifiers(ModifierState {
        shift: true,
        ..ModifierState::default()
    });
    t.press_key("F10");
    assert_eq!(hits.get(), 2);
    // Shift with the menu key sends nothing.
    t.press_key("ContextMenu");
    t.set_modifiers(ModifierState::default());
    assert_eq!(hits.get(), 2);
    // Nor does F10 alone.
    t.press_key("F10");
    assert_eq!(hits.get(), 2);
}

#[test]
fn in_a_field_the_menu_key_opens_the_text_menu() {
    let hits = Rc::new(Cell::new(0));
    let mut t = mount(hits.clone());
    t.focus("#field");
    assert!(!t.app().is_text_context_menu_open());

    t.press_key("ContextMenu");
    assert!(t.app().is_text_context_menu_open());
    assert_eq!(hits.get(), 0);
    t.press_key("Escape");
    assert!(!t.app().is_text_context_menu_open());
}
