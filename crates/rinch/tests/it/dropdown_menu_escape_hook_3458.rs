//! #3458: a `DropdownMenu`'s `on_key` hook is offered Escape before the menu
//! closes on it (#3442's fix, in `menu_nav::arm_menu_keys`). #3442's tests
//! build a `ContextMenu`; these pin that `DropdownMenu` hands its hook to the
//! same machinery, so dropping `on_key` from its `MenuNavOptions` fails here.
//!
//! Driven through `TestApp` under the real theme and component stylesheets;
//! rows are 30px tall and the panel has a fixed width, so nothing here
//! depends on the host's fonts.

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_components::{DropdownMenu, DropdownMenuDropdown, DropdownMenuItem, DropdownMenuTarget};
use rinch_core::{Component, KeyEventData};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const FIXTURE_CSS: &str = "
html, body { margin: 0; }
.rinch-dropdown-menu__item { height: 30px; padding: 0 8px; font-size: 12px; line-height: 30px; }
#trigger { width: 100px; height: 30px; }
";

struct Fixture {
    t: TestApp,
    open: Signal<bool>,
    /// Each key the hook was offered.
    seen: Rc<RefCell<Vec<String>>>,
    /// How many times the menu asked `on_close`.
    closes: Rc<Cell<u32>>,
}

/// A controlled dropdown menu, opened, whose `on_key` records each key it
/// is offered and consumes `consume`; `on_close` closes it.
fn mount(consume: &'static str) -> Fixture {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let closes = Rc::new(Cell::new(0));
    let open_out = Rc::new(Cell::new(None::<Signal<bool>>));
    let (seen_in, closes_in, open_in) = (seen.clone(), closes.clone(), open_out.clone());
    let mut t = TestApp::builder(move |scope: &mut RenderScope| {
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

        let state = Signal::new(false);
        open_in.set(Some(state));
        let trigger = scope.create_element("button");
        trigger.set_attribute("id", "trigger");
        let target = DropdownMenuTarget.render(scope, &[trigger]);
        let rows: Vec<NodeHandle> = [("alpha", "Alpha"), ("beta", "Beta")]
            .into_iter()
            .map(|(id, label)| {
                let text = scope.create_text(label);
                let row = DropdownMenuItem::default().render(scope, &[text]);
                row.set_attribute("id", id);
                row
            })
            .collect();
        let list = DropdownMenuDropdown.render(scope, &rows);
        let (seen, closes) = (seen_in.clone(), closes_in.clone());
        let menu = DropdownMenu {
            opened_fn: Some(Rc::new(move || state.get())),
            width: "200px".into(),
            on_close: Some(Callback::new(move || {
                closes.set(closes.get() + 1);
                state.set(false);
            })),
            on_key: Some(Rc::new(move |k: &KeyEventData| {
                seen.borrow_mut().push(k.key.clone());
                k.key == consume
            })),
            ..Default::default()
        };
        root.append_child(&menu.render(scope, &[target, list]));
        root
    })
    .size(800, 600)
    .mount();
    let open = open_out.get().expect("the fixture rendered");
    open.set(true);
    t.settle();
    assert!(shown(&t), "positive control: the app's state opened it");
    Fixture {
        t,
        open,
        seen,
        closes,
    }
}

fn shown(t: &TestApp) -> bool {
    t.bounds("#alpha").width > 0.0
}

/// The issue's case: a hook that consumes Escape keeps the menu open, and
/// the menu asks no `on_close`.
#[test]
fn a_dropdown_menus_hook_that_consumes_escape_keeps_it_open() {
    let Fixture {
        mut t,
        open,
        seen,
        closes,
    } = mount("Escape");
    t.press_key("Escape");
    assert_eq!(*seen.borrow(), vec!["Escape".to_string()]);
    assert_eq!(closes.get(), 0, "the hook consumed Escape: no on_close");
    assert!(open.get() && shown(&t), "the menu stays open");
}

/// The control: a hook that declines Escape is offered it once, and the
/// menu then closes on it as before.
#[test]
fn a_dropdown_menus_hook_that_declines_escape_is_offered_it_and_the_menu_closes() {
    let Fixture {
        mut t,
        open,
        seen,
        closes,
    } = mount("x");
    t.press_key("Escape");
    assert_eq!(*seen.borrow(), vec!["Escape".to_string()]);
    assert_eq!(closes.get(), 1, "a declined Escape asks on_close");
    assert!(!open.get() && !shown(&t), "and the menu closes");
}
