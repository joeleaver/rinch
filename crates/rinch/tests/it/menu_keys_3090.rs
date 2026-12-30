//! #3090: an open menu's keys reach it before an app's `on_app_key` listener,
//! whenever that was registered. Here it is registered first and takes
//! everything it hears, so a key it did not hear is one the menu (or the
//! default action the menu kept it for) had.
//!
//! Driven through `TestApp` under the real theme and component stylesheets.

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_components::{
    DropdownMenu, DropdownMenuDropdown, DropdownMenuItem, DropdownMenuSub, DropdownMenuTarget,
    Modal,
};
use rinch_core::{Component, KeyEventData};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

#[derive(Clone, Copy)]
struct State {
    open: Signal<bool>,
    dialog: Signal<bool>,
}

struct Fixture {
    t: TestApp,
    /// The presses the app's listener heard.
    app: Log,
    /// The items activated.
    picked: Log,
    /// The keys the menu's `on_key` was offered.
    hook: Log,
    s: State,
}

fn item(scope: &mut RenderScope, label: &'static str, id: &str, picked: &Log) -> NodeHandle {
    let text = scope.create_text(label);
    let picked = picked.clone();
    let node = DropdownMenuItem {
        onclick: Some(Callback::new(move || {
            picked.borrow_mut().push(label.into())
        })),
        ..Default::default()
    }
    .render(scope, &[text]);
    node.set_attribute("id", id);
    node
}

/// A menu of Alpha, Beta, More ▸ (Inner, Other) and a text field, beside a
/// dialog with a button. `m` opens the menu when it is closed (the app's
/// shortcut); `takes_all` is whether the app's listener consumes the rest.
fn mount(takes_all: bool, close_on_escape: bool) -> Fixture {
    let (app, picked, hook): (Log, Log, Log) = Default::default();
    let out = Rc::new(Cell::new(None::<State>));
    let (app_in, picked_in, hook_in, out_in) =
        (app.clone(), picked.clone(), hook.clone(), out.clone());
    let mut t = TestApp::builder(move |scope: &mut RenderScope| {
        let s = State {
            open: Signal::new(false),
            dialog: Signal::new(false),
        };
        out_in.set(Some(s));
        let _ = on_app_key(move |k: &KeyEventData| {
            if k.is_down() {
                app_in.borrow_mut().push(k.key.clone());
                if k.key == "m" && !s.open.get() {
                    s.open.set(true);
                    return true;
                }
            }
            takes_all
        });

        let root = scope.create_element("div");
        let sheet = scope.create_element("style");
        let css = scope.create_text(&format!(
            "{}{}",
            rinch_theme::generate_theme_css(&rinch_theme::Theme::default()),
            rinch_components::generate_component_css()
        ));
        sheet.append_child(&css);
        root.append_child(&sheet);

        let trigger = scope.create_element("button");
        trigger.set_attribute("id", "trigger");
        let target = DropdownMenuTarget.render(scope, &[trigger]);
        let inner = [
            item(scope, "Inner", "inner", &picked_in),
            item(scope, "Other", "other", &picked_in),
        ];
        let more = DropdownMenuSub {
            label: "More".into(),
            ..Default::default()
        }
        .render(scope, &inner);
        let field = scope.create_element("input");
        field.set_attribute("id", "field");
        let rows = [
            item(scope, "Alpha", "alpha", &picked_in),
            item(scope, "Beta", "beta", &picked_in),
            more,
            field,
        ];
        let list = DropdownMenuDropdown.render(scope, &rows);
        let menu = DropdownMenu {
            opened_fn: Some(Rc::new(move || s.open.get())),
            on_close: Some(Callback::new(move || s.open.set(false))),
            close_on_focus_leave: false,
            close_on_escape,
            on_key: Some(Rc::new(move |k: &KeyEventData| {
                hook_in.borrow_mut().push(k.key.clone());
                false
            })),
            ..Default::default()
        };
        root.append_child(&menu.render(scope, &[target, list]));

        let button = scope.create_element("button");
        button.set_attribute("id", "in-dialog");
        let dialog = Modal {
            opened_fn: Some(Rc::new(move || s.dialog.get())),
            ..Default::default()
        };
        root.append_child(&dialog.render(scope, &[button]));
        root
    })
    .size(800, 600)
    .mount();
    t.settle();
    let s = out.get().expect("the fixture rendered");
    Fixture {
        t,
        app,
        picked,
        hook,
        s,
    }
}

impl Fixture {
    /// Open the menu, or close it, with the focus on `focus`.
    fn put(&mut self, open: bool, focus: &str) {
        self.s.open.set(false);
        self.t.settle();
        self.s.open.set(open);
        self.t.settle();
        self.t.focus(focus);
        self.t.settle();
        self.app.borrow_mut().clear();
    }

    /// Press `key`; whether the app's listener heard it.
    fn app_hears(&mut self, key: &str) -> bool {
        self.app.borrow_mut().clear();
        self.t.press_key(key);
        self.t.settle();
        !self.app.borrow().is_empty()
    }

    fn focused(&self) -> String {
        self.t
            .focused()
            .and_then(|n| n.get_attribute("id"))
            .unwrap_or_default()
    }
}

/// The table: with the menu closed the app hears every key; open, only the
/// ones the menu has no use for; and a text field in the menu keeps none from
/// the app that it did not before.
#[test]
fn which_keys_an_app_listener_that_takes_everything_hears() {
    let mut f = mount(true, true);
    //  key, menu closed, open with the focus on: an item, the trigger, a field
    let table = [
        ("ArrowDown", true, false, false, true),
        ("ArrowUp", true, false, false, true),
        ("Home", true, false, false, true),
        ("End", true, false, false, true),
        ("a", true, false, false, true),
        ("Enter", true, false, false, true),
        ("Space", true, false, false, true),
        ("Tab", true, false, false, true),
        ("Escape", true, false, false, false),
        ("ArrowLeft", true, true, true, true),
        ("F5", true, true, true, true),
    ];
    for (key, closed, item, trigger, field) in table {
        for (state, open, focus, want) in [
            ("closed", false, "#trigger", closed),
            ("item", true, "#beta", item),
            ("trigger", true, "#trigger", trigger),
            ("field", true, "#field", field),
        ] {
            f.put(open, focus);
            assert_eq!(f.app_hears(key), want, "{key}, {state}");
        }
    }
}

/// The keys do what they do without the app's listener, in the menu and in a
/// submenu, and the app hears none of them.
#[test]
fn the_menu_works_under_an_app_listener_that_takes_everything() {
    let mut f = mount(true, true);
    f.put(true, "#trigger");
    for (key, at) in [
        ("ArrowDown", "alpha"),
        ("End", ""), // More ▸, whose row has no id
        ("ArrowRight", "inner"),
        ("ArrowDown", "other"),
        ("Home", "inner"),
    ] {
        assert!(!f.app_hears(key), "{key}");
        assert_eq!(f.focused(), at, "after {key}");
    }
    assert!(!f.app_hears("Enter"));
    assert_eq!(*f.picked.borrow(), ["Inner"], "Enter activated it, once");

    f.put(true, "#beta");
    assert!(!f.app_hears("Space"));
    assert_eq!(*f.picked.borrow(), ["Inner", "Beta"], "and Space");

    // Escape closes, and the closed menu takes nothing.
    f.put(true, "#beta");
    assert!(!f.app_hears("Escape"));
    assert!(!f.s.open.get());
    assert!(f.app_hears("ArrowDown"));
}

/// A field in the menu is typed in: the menu's type-ahead and arrows leave it.
#[test]
fn a_text_field_in_the_menu_keeps_its_typing() {
    let mut f = mount(false, true);
    f.put(true, "#field");
    f.t.type_text("ab");
    f.t.press_key("Home");
    f.t.type_text("c");
    assert_eq!(f.t.value("#field").as_deref(), Some("cab"));
    assert_eq!(f.focused(), "field");
    assert!(f.picked.borrow().is_empty());
}

/// A dialog opened over the menu has the keyboard.
#[test]
fn a_dialog_over_the_open_menu_keeps_its_keys() {
    let mut f = mount(true, true);
    f.put(true, "#beta");
    f.s.dialog.set(true);
    f.t.settle();
    f.t.focus("#in-dialog");
    f.t.settle();
    assert!(f.app_hears("ArrowDown"));
    assert_eq!(f.focused(), "in-dialog");
}

/// The shortcut that opened the menu, still held, picks nothing in it: its
/// repeats go to the app. A fresh press of the same key is the menu's.
#[test]
fn a_held_opening_shortcut_is_not_type_ahead() {
    let mut f = mount(true, true);
    f.t.focus("#trigger");
    f.t.key_down("m");
    f.t.settle();
    assert!(f.s.open.get(), "positive control: the shortcut opened it");
    f.app.borrow_mut().clear();
    // `m` typed again without a release is what a repeat looks like only when
    // the platform says so.
    let repeat = rinch::platform::PlatformEvent::KeyDown {
        key: rinch::platform::KeyCode::KeyM,
        logical_key: Some("m".into()),
        text: Some("m".into()),
        modifiers: Default::default(),
        repeat: rinch::platform::KeyRepeat::Repeat,
    };
    f.t.app().handle_event(repeat, (800, 600), 1.0);
    f.t.settle();
    assert_eq!(*f.app.borrow(), ["m"], "the repeat is the app's");
    f.t.key_up("m");
    // Fresh: type-ahead opens "More", the only row under `m`.
    assert!(!f.app_hears("m"));
    assert_eq!(f.focused(), "inner");
}

/// `on_key` hears Escape once, whichever way `close_on_escape` is set, and
/// ahead of the app.
#[test]
fn the_hook_hears_escape_once_before_the_app() {
    for close_on_escape in [true, false] {
        let mut f = mount(true, close_on_escape);
        f.put(true, "#beta");
        f.hook.borrow_mut().clear();
        assert_eq!(f.app_hears("Escape"), !close_on_escape);
        assert_eq!(*f.hook.borrow(), ["Escape"]);
        assert_eq!(f.s.open.get(), !close_on_escape);
    }
}
