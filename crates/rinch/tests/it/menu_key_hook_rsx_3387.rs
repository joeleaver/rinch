//! #3387: a menu's `on_key` hook (`MenuKeyHook`, an `Rc<dyn Fn(&KeyEventData)
//! -> bool>`) is set from `rsx!` with a plain closure, as every other callback
//! prop is, and the menu calls the closure it was given.
//!
//! Driven through `TestApp` under the real theme and component stylesheets;
//! rows are 30px tall and the panel's width is `min_width`, so nothing here
//! depends on the host's fonts.

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_components::{ContextMenu, ContextMenuDropdown, ContextMenuTarget, DropdownMenuItem};
use std::cell::RefCell;
use std::rc::Rc;

const FIXTURE_CSS: &str = "
html, body { margin: 0; }
.rinch-dropdown-menu__item { height: 30px; padding: 0 8px; font-size: 12px; line-height: 30px; }
#target { width: 800px; height: 600px; }
";

type Seen = Rc<RefCell<Vec<String>>>;

/// A context menu over the window whose `on_key`, written in `rsx!` as a
/// closure, records every key it is offered and consumes `consume`.
fn mount(consume: &'static str) -> (TestApp, Seen) {
    let seen: Seen = Rc::new(RefCell::new(Vec::new()));
    let seen_in = seen.clone();
    let t = TestApp::builder(move |__scope: &mut RenderScope| {
        let css = format!(
            "{}{}{FIXTURE_CSS}",
            rinch_theme::generate_theme_css(&rinch_theme::Theme::default()),
            rinch_components::generate_component_css()
        );
        rsx! {
            div {
                style { {css} }
                ContextMenu {
                    min_width: 200.0f32,
                    on_key: move |k: &KeyEventData| {
                        seen_in.borrow_mut().push(k.key.clone());
                        k.key == consume
                    },
                    ContextMenuTarget { div { id: "target" } }
                    ContextMenuDropdown {
                        DropdownMenuItem { "id": "alpha", "Alpha" }
                        DropdownMenuItem { "id": "beta", "Beta" }
                    }
                }
            }
        }
    })
    .size(800, 600)
    .mount();
    (t, seen)
}

fn shown(t: &TestApp) -> bool {
    t.bounds("#alpha").width > 0.0
}

fn focused_id(t: &TestApp) -> Option<String> {
    t.focused().and_then(|n| n.get_attribute("id"))
}

/// The hook is offered the menu's keys first; a key it does not consume goes
/// on to the menu (ArrowDown selects the first item).
#[test]
fn an_rsx_closure_is_the_menus_key_hook() {
    let (mut t, seen) = mount("x");
    t.right_click(50.0, 50.0);
    assert!(shown(&t), "positive control: the right press opened it");
    t.press_key("x");
    t.press_key("ArrowDown");
    assert_eq!(
        *seen.borrow(),
        vec!["x".to_string(), "ArrowDown".to_string()]
    );
    assert_eq!(
        focused_id(&t).as_deref(),
        Some("alpha"),
        "an unconsumed ArrowDown still walks the menu"
    );
}

/// What the closure returns is the hook's answer: a consumed ArrowDown moves
/// nothing.
#[test]
fn the_closures_answer_consumes_the_key() {
    let (mut t, seen) = mount("ArrowDown");
    t.right_click(50.0, 50.0);
    assert!(shown(&t), "positive control: the right press opened it");
    let before = focused_id(&t);
    t.press_key("ArrowDown");
    assert_eq!(*seen.borrow(), vec!["ArrowDown".to_string()]);
    assert_eq!(focused_id(&t), before, "the hook consumed ArrowDown");
    assert!(shown(&t));
}
