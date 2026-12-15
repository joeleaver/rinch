//! #3442: a menu's `on_key` hook is offered Escape before the menu closes on
//! it, as it is offered every other key the open menu answers. Escape reaches
//! the menu through its dismiss entry, not the app key listener the other keys
//! come by, so the entry offers it to the hook first.
//!
//! Driven through `TestApp` under the real theme and component stylesheets;
//! rows are 30px tall and the panel's width is `min_width`, so nothing here
//! depends on the host's fonts.

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_components::{ContextMenu, ContextMenuDropdown, ContextMenuTarget, DropdownMenuItem};
use rinch_core::{Component, KeyEventData, ModifierState};
use std::cell::RefCell;
use std::rc::Rc;

const FIXTURE_CSS: &str = "
html, body { margin: 0; }
.rinch-dropdown-menu__item { height: 30px; padding: 0 8px; font-size: 12px; line-height: 30px; }
#target { width: 800px; height: 600px; }
";

/// Each key the hook was offered, `Shift+`-prefixed when Shift was held.
type Seen = Rc<RefCell<Vec<String>>>;

/// A context menu over the window whose `on_key` records each key it is
/// offered and consumes `consume`.
fn mount(consume: &'static str, close_on_escape: bool) -> (TestApp, Seen) {
    let seen: Seen = Rc::new(RefCell::new(Vec::new()));
    let seen_in = seen.clone();
    let t = TestApp::builder(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let sheet = scope.create_element("style");
        let css = format!(
            "{}{}{FIXTURE_CSS}",
            rinch_theme::generate_theme_css(&rinch_theme::Theme::default()),
            rinch_components::generate_component_css()
        );
        let css = scope.create_text(&css);
        sheet.append_child(&css);
        root.append_child(&sheet);

        let target = scope.create_element("div");
        target.set_attribute("id", "target");
        let target = ContextMenuTarget.render(scope, &[target]);
        let rows: Vec<NodeHandle> = [("alpha", "Alpha"), ("beta", "Beta")]
            .into_iter()
            .map(|(id, label)| {
                let text = scope.create_text(label);
                let row = DropdownMenuItem::default().render(scope, &[text]);
                row.set_attribute("id", id);
                row
            })
            .collect();
        let list = ContextMenuDropdown.render(scope, &rows);
        let seen = seen_in.clone();
        let menu = ContextMenu {
            min_width: Some(200.0),
            close_on_escape,
            on_key: Some(Rc::new(move |k: &KeyEventData| {
                let shift = if k.shift { "Shift+" } else { "" };
                seen.borrow_mut().push(format!("{shift}{}", k.key));
                k.key == consume
            })),
            ..Default::default()
        };
        root.append_child(&menu.render(scope, &[target, list]));
        root
    })
    .size(800, 600)
    .mount();
    (t, seen)
}

fn shown(t: &TestApp) -> bool {
    t.bounds("#alpha").width > 0.0
}

fn open(t: &mut TestApp) {
    t.right_click(50.0, 50.0);
    assert!(shown(t), "positive control: the right press opened it");
}

/// The issue's repro: a hook that consumes Escape keeps the menu open.
#[test]
fn a_hook_that_consumes_escape_keeps_the_menu_open() {
    let (mut t, seen) = mount("Escape", true);
    open(&mut t);
    t.press_key("Escape");
    assert_eq!(*seen.borrow(), vec!["Escape".to_string()]);
    assert!(
        shown(&t),
        "the hook consumed Escape, so the menu stays open"
    );
}

/// A hook that declines Escape is still offered it, once, and the menu then
/// closes on it as before.
#[test]
fn a_hook_that_declines_escape_is_offered_it_and_the_menu_closes() {
    let (mut t, seen) = mount("x", true);
    open(&mut t);
    t.press_key("Escape");
    assert_eq!(*seen.borrow(), vec!["Escape".to_string()]);
    assert!(!shown(&t), "a declined Escape closes the menu");
}

/// The hook gets the press itself, modifiers included, not a stand-in.
#[test]
fn the_hook_is_offered_the_escape_press_with_its_modifiers() {
    let (mut t, seen) = mount("x", true);
    open(&mut t);
    t.set_modifiers(ModifierState {
        shift: true,
        ..Default::default()
    });
    t.press_key("Escape");
    assert_eq!(*seen.borrow(), vec!["Shift+Escape".to_string()]);
}

/// With `close_on_escape: false` the menu takes no Escape, and the hook is
/// offered it as it is any other key (unchanged by the fix): once.
#[test]
fn without_close_on_escape_the_hook_is_offered_escape_once_and_the_menu_stays() {
    let (mut t, seen) = mount("x", false);
    open(&mut t);
    t.press_key("Escape");
    assert_eq!(*seen.borrow(), vec!["Escape".to_string()]);
    assert!(shown(&t));
}
