//! #3090: an open menu's keys reach it before an app's `on_app_key` listener,
//! whenever that was registered. Here it is registered first and takes
//! everything it hears, so a key it did not hear is one the menu (or the
//! default action the menu kept it for) had.
//!
//! Driven through `TestApp` under the real theme and component stylesheets.

use rinch::platform::{KeyCode, KeyRepeat, PlatformEvent};
use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_components::{
    DropdownMenu, DropdownMenuDropdown, DropdownMenuItem, DropdownMenuSub, DropdownMenuTarget,
    Modal,
};
use rinch_core::events::ModifierState;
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
    /// What the widgets and the surfaces heard: "down a", "up a".
    heard: Log,
    /// Whether they consume it.
    claims: Rc<Cell<bool>>,
    s: State,
}

/// A registered widget (`{id}`) and a render surface (`{id}-surface`) that
/// answer keys themselves.
fn key_takers(
    scope: &mut RenderScope,
    id: &str,
    heard: &Log,
    claims: &Rc<Cell<bool>>,
) -> NodeHandle {
    let group = scope.create_element("div");
    let widget = scope.create_element("div");
    widget.set_attribute("id", id);
    widget.set_attribute("tabindex", "0");
    let (log, c) = (heard.clone(), claims.clone());
    register_focus_target(
        &widget,
        FocusEntry::new()
            .on_ime(|_| {})
            .on_key(move |k: &KeyEventData| {
                let phase = if k.is_down() { "down" } else { "up" };
                log.borrow_mut().push(format!("{phase} {}", k.key));
                c.get()
            }),
    );
    let surface = create_render_surface();
    let log = heard.clone();
    surface.set_event_handler(move |e| match e {
        SurfaceEvent::KeyDown(k) => log.borrow_mut().push(format!("down {}", k.key)),
        SurfaceEvent::KeyUp(k) => log.borrow_mut().push(format!("up {}", k.key)),
        _ => {}
    });
    let c = claims.clone();
    surface.set_key_handler(move |_| c.get());
    let canvas = scope.create_element("div");
    canvas.set_attribute("id", &format!("{id}-surface"));
    canvas.set_attribute("style", "width: 60px; height: 20px;");
    let surface = RenderSurface {
        surface: Some(surface),
        ..Default::default()
    };
    canvas.append_child(&surface.render(scope, &[]));
    group.append_child(&widget);
    group.append_child(&canvas);
    group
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

/// A menu of Alpha, Beta, More ▸ (Inner, Other), a text field, an editor and
/// the key takers `in`, beside the key takers `out` and a dialog with a
/// button, a field and the key takers `dialog`. `m` opens the menu when it is closed (the app's
/// shortcut); `takes_all` is whether the app's listener consumes the rest.
fn mount(takes_all: bool, close_on_escape: bool) -> Fixture {
    let (app, picked, hook, heard): (Log, Log, Log, Log) = Default::default();
    let claims = Rc::new(Cell::new(true));
    let (heard_in, claims_in) = (heard.clone(), claims.clone());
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
        let handle = rinch::editor::create_editor();
        let editor = handle.mount(scope);
        editor.set_attribute("id", "editor");
        let rows = [
            item(scope, "Alpha", "alpha", &picked_in),
            item(scope, "Beta", "beta", &picked_in),
            more,
            field,
            editor,
            key_takers(scope, "in", &heard_in, &claims_in),
        ];
        let list = DropdownMenuDropdown.render(scope, &rows);
        let menu = DropdownMenu {
            opened_fn: Some(Rc::new(move || s.open.get())),
            on_close: Some(Callback::new(move || s.open.set(false))),
            close_on_focus_leave: false,
            close_on_click_outside: false,
            close_on_escape,
            on_key: Some(Rc::new(move |k: &KeyEventData| {
                hook_in.borrow_mut().push(k.key.clone());
                false
            })),
            ..Default::default()
        };
        root.append_child(&key_takers(scope, "out", &heard_in, &claims_in));
        root.append_child(&menu.render(scope, &[target, list]));

        let button = scope.create_element("button");
        button.set_attribute("id", "in-dialog");
        let field = scope.create_element("input");
        field.set_attribute("id", "dialog-field");
        let takers = key_takers(scope, "dialog", &heard_in, &claims_in);
        let dialog = Modal {
            opened_fn: Some(Rc::new(move || s.dialog.get())),
            ..Default::default()
        };
        root.append_child(&dialog.render(scope, &[button, field, takers]));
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
        heard,
        claims,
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

    /// An auto-repeat of the held letter `key`.
    fn repeat(&mut self, key: &str) {
        let repeat = PlatformEvent::KeyDown {
            key: match key {
                "m" => KeyCode::KeyM,
                "z" => KeyCode::KeyZ,
                _ => panic!("no code for {key}"),
            },
            logical_key: Some(key.into()),
            text: Some(key.into()),
            modifiers: Default::default(),
            repeat: KeyRepeat::Repeat,
        };
        self.t.app().handle_event(repeat, (800, 600), 1.0);
    }

    fn focused(&self) -> String {
        self.t
            .focused()
            .and_then(|n| n.get_attribute("id"))
            .unwrap_or_default()
    }
}

/// The table: with the menu closed the app hears every key; open, only the
/// ones the menu has no use for; a text field in the menu keeps none from the app
/// that it did not before; and a widget in it that takes every key has them all.
#[test]
fn which_keys_an_app_listener_that_takes_everything_hears() {
    let mut f = mount(true, true);
    //  key, menu closed, open with the focus on: an item, the trigger, a field, a widget
    let table = [
        ("ArrowDown", true, false, false, true, false),
        ("ArrowUp", true, false, false, true, false),
        ("Home", true, false, false, true, false),
        ("End", true, false, false, true, false),
        ("a", true, false, false, true, false),
        ("Enter", true, false, false, true, false),
        ("Space", true, false, false, true, false),
        ("Tab", true, false, false, true, false),
        ("Escape", true, false, false, false, false),
        ("ArrowLeft", true, true, true, true, false),
        ("F5", true, true, true, true, false),
    ];
    for (key, closed, item, trigger, field, widget) in table {
        for (state, open, focus, want) in [
            ("closed", false, "#trigger", closed),
            ("item", true, "#beta", item),
            ("trigger", true, "#trigger", trigger),
            ("field", true, "#field", field),
            ("widget", true, "#in", widget),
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

    // So does a rich-text editor.
    f.put(true, "#editor");
    f.t.type_text("ab");
    f.t.press_key("Home");
    f.t.type_text("c");
    assert!(
        f.t.text("#editor").contains("cab"),
        "{}",
        f.t.text("#editor")
    );
    assert!(f.picked.borrow().is_empty());
}

/// Who has the keyboard inside the menu hears a key first, its release too,
/// and the menu what it leaves; outside the menu it hears nothing of a key the
/// menu takes, the release included.
#[test]
fn a_widget_or_surface_comes_first_only_inside_the_menu() {
    for surface in [false, true] {
        let mut f = mount(true, true);
        let give = |f: &mut Fixture, id: &str| {
            f.put(false, "#trigger");
            if id == "in" {
                f.put(true, "#trigger");
            }
            if surface {
                f.t.click_on(format!("#{id}-surface").as_str());
            } else {
                f.t.focus(format!("#{id}").as_str());
            }
            f.s.open.set(true);
            f.t.settle();
            f.heard.borrow_mut().clear();
            f.picked.borrow_mut().clear();
        };
        let heard = |f: &Fixture| f.heard.borrow_mut().split_off(0);

        give(&mut f, "in");
        for key in ["ArrowDown", "Home", "a", "Enter"] {
            assert!(!f.app_hears(key), "{key}, surface {surface}");
            assert_eq!(heard(&f), [format!("down {key}"), format!("up {key}")]);
        }
        assert!(f.picked.borrow().is_empty());

        // Declined, a key is the menu's: offered to the holder once.
        f.claims.set(false);
        assert!(!f.app_hears("a"));
        assert_eq!(heard(&f)[0], "down a");
        assert!(!f.heard.borrow().contains(&"down a".to_string()));
        assert_eq!(*f.picked.borrow(), ["Alpha"]);
        f.claims.set(true);

        give(&mut f, "out");
        assert!(!f.app_hears("z"), "type-ahead that matches nothing");
        assert_eq!(heard(&f), [""; 0], "surface {surface}");
        assert!(!f.app_hears("ArrowDown"));
        assert_eq!(f.focused(), "alpha");
        assert_eq!(heard(&f), [""; 0], "surface {surface}");
        assert!(f.picked.borrow().is_empty());
    }
}

/// A key's release goes to the widget or surface that has the keyboard, unless
/// the menu took its press and that one heard no repeat of it since: whatever
/// opens, closes or moves between the press, its repeats and the release.
#[test]
fn a_release_goes_where_the_key_was_last_heard() {
    // `z` matches no row, so the menu takes it and stays open.
    let table: [(&str, &[&str]); 12] = [
        ("open, down z, up z", &[]),
        ("open, down z, close, up z", &[]),
        ("open, down z, close, again z, up z", &["down z", "up z"]),
        // Held as the menu opens, a letter is no type-ahead: not the menu's.
        ("down z, open, again z, up z", &["down z", "down z", "up z"]),
        // With another key pressed since, the menu takes its repeats.
        (
            "down z, down y, open, again z, up z",
            &["down z", "down y", "up z"],
        ),
        (
            "open, down z, close, again z, open, again z, up z",
            &["down z", "down z", "up z"],
        ),
        ("open, down z, close, move, up z", &[]),
        (
            "open, down z, close, move, again z, up z",
            &["down z", "up z"],
        ),
        // The window loses the focus: the key still held, or let go elsewhere.
        (
            "open, down z, close, blur, focus, again z, up z",
            &["down z", "up z"],
        ),
        (
            "open, down z, close, blur, focus, down z, up z",
            &["down z", "up z"],
        ),
        (
            "open, down z, close, down y, up z, up y",
            &["down y", "up y"],
        ),
        // A chord whose modifier is let go first.
        (
            "open, shift, down z, close, unshift, again z, up z",
            &["down z", "up z"],
        ),
    ];
    for surface in [false, true] {
        for (steps, want) in table {
            let mut f = mount(false, true);
            let hold = |f: &mut Fixture, surface: bool| {
                if surface {
                    f.t.click_on("#out-surface");
                } else {
                    f.t.focus("#out");
                }
            };
            hold(&mut f, surface);
            f.t.settle();
            f.heard.borrow_mut().clear();
            for step in steps.split(", ") {
                match step.split_once(' ') {
                    Some(("down", key)) => f.t.key_down(key),
                    Some(("again", key)) => f.repeat(key),
                    Some(("up", key)) => f.t.key_up(key),
                    _ => match step {
                        "move" => hold(&mut f, !surface),
                        "blur" | "focus" => f.t.window_focus(step == "focus"),
                        "shift" | "unshift" => f.t.set_modifiers(ModifierState {
                            shift: step == "shift",
                            ..Default::default()
                        }),
                        _ => f.s.open.set(step == "open"),
                    },
                }
                f.t.settle();
            }
            assert_eq!(*f.heard.borrow(), want, "{steps}, surface {surface}");
        }
    }
}

/// A dialog opened over the menu has the keyboard, whatever in it holds it; one
/// the menu was opened from does not keep it from the menu.
#[test]
fn a_dialog_over_the_open_menu_keeps_its_keys() {
    // Focus on, whether it takes its keys itself.
    for (at, takes) in [
        ("#in-dialog", false),
        ("#dialog-field", false),
        ("#dialog", true),
        ("#dialog-surface", true),
    ] {
        let mut f = mount(true, true);
        let hold = |f: &mut Fixture| {
            f.s.dialog.set(true);
            f.t.settle();
            if at == "#dialog-surface" {
                f.t.click_on(at);
            } else {
                f.t.focus(at);
            }
            f.t.settle();
            f.heard.borrow_mut().clear();
        };
        f.put(true, "#beta");
        hold(&mut f);
        assert!(f.s.open.get(), "positive control, {at}");
        for key in ["ArrowDown", "a", "Enter"] {
            assert_eq!(f.app_hears(key), !takes, "{key}, {at}");
            let heard = f.heard.borrow_mut().split_off(0);
            let want = [format!("down {key}"), format!("up {key}")];
            assert_eq!(heard, want[..if takes { 2 } else { 0 }], "{key}, {at}");
        }
        assert!(f.picked.borrow().is_empty(), "{at}");

        let mut f = mount(true, true);
        hold(&mut f);
        f.s.open.set(true);
        f.t.settle();
        let field = at == "#dialog-field";
        assert_eq!(f.app_hears("ArrowDown"), field, "opened from {at}");
        assert!(f.heard.borrow().is_empty(), "opened from {at}");
    }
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
    f.repeat("m");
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

    // An Escape an input method composes with is not the hook's alone.
    let mut f = mount(true, false);
    f.put(true, "#field");
    let preedit = rinch::platform::PlatformEvent::Ime(rinch::platform::ImeEvent::Preedit {
        text: "ka".into(),
        cursor: None,
    });
    f.t.app().handle_event(preedit, (800, 600), 1.0);
    f.hook.borrow_mut().clear();
    assert!(!f.app_hears("Escape"), "the input method's");
    assert!(f.hook.borrow().is_empty());
}
