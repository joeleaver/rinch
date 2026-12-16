//! #2170: `ContextMenu` behaves as Chrome's native context menu does, and
//! every choice it makes is an option.
//!
//! Driven through `TestApp` under the real theme and component stylesheets.
//! Rows are 30px tall and the panel's width comes from `min_width`, so no
//! geometry here depends on the host's fonts.

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_components::{
    ContextMenu, ContextMenuDropdown, ContextMenuHandle, ContextMenuOpenHook, ContextMenuTarget,
    DropdownMenuItem,
};
use rinch_core::Component;
use rinch_core::reactive::ElementBounds;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const VP: (u32, u32) = (800, 600);

const FIXTURE_CSS: &str = "
html, body { margin: 0; }
.rinch-dropdown-menu__item { height: 30px; padding: 0 8px; font-size: 12px; line-height: 30px; }
#a { position: absolute; left: 0; top: 0; width: 400px; height: 300px; }
#b { position: absolute; left: 400px; top: 0; width: 400px; height: 300px; }
#outside { position: absolute; left: 0; top: 400px; width: 200px; height: 40px; }
";

type Log = Rc<RefCell<Vec<String>>>;

fn item(scope: &mut RenderScope, label: &'static str, id: &str, log: &Log) -> NodeHandle {
    let text = scope.create_text(label);
    let log = log.clone();
    let node = DropdownMenuItem {
        onclick: Some(Callback::new(move || log.borrow_mut().push(label.into()))),
        ..Default::default()
    }
    .render(scope, &[text]);
    node.set_attribute("id", id);
    node
}

/// Alpha, Beta, Bravo, Gamma, with ids `<prefix>-alpha`…
fn items(scope: &mut RenderScope, prefix: &str, log: &Log) -> NodeHandle {
    let kids = [
        item(scope, "Alpha", &format!("{prefix}-alpha"), log),
        item(scope, "Beta", &format!("{prefix}-beta"), log),
        item(scope, "Bravo", &format!("{prefix}-bravo"), log),
        item(scope, "Gamma", &format!("{prefix}-gamma"), log),
    ];
    ContextMenuDropdown.render(scope, &kids)
}

/// A menu over `#a` (and, with `b`, a second one over `#b`), a button
/// `#outside` that logs its clicks, and a focusable `#a-inner` in `#a`.
struct Fixture {
    t: TestApp,
    log: Log,
}

fn mount(
    a: impl FnOnce() -> ContextMenu + 'static,
    b: Option<Box<dyn FnOnce() -> ContextMenu>>,
) -> Fixture {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let log_in = log.clone();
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

        let target_a = scope.create_element("div");
        target_a.set_attribute("id", "a");
        if b.is_none() {
            // Alone, it covers the window.
            target_a.set_attribute("style", "width: 800px; height: 600px;");
        }
        let inner = scope.create_element("div");
        inner.set_attribute("id", "a-inner");
        inner.set_attribute("tabindex", "0");
        inner.set_attribute("style", "width: 100px; height: 30px;");
        target_a.append_child(&inner);
        let target_a = ContextMenuTarget.render(scope, &[target_a]);
        let list = items(scope, "a", &log_in);
        root.append_child(&a().render(scope, &[target_a, list]));

        if let Some(b) = b {
            let target_b = scope.create_element("div");
            target_b.set_attribute("id", "b");
            let target_b = ContextMenuTarget.render(scope, &[target_b]);
            let list = items(scope, "b", &log_in);
            root.append_child(&b().render(scope, &[target_b, list]));
        }

        let outside = scope.create_element("button");
        outside.set_attribute("id", "outside");
        let log = log_in.clone();
        let id = scope.register_handler(move || log.borrow_mut().push("outside".into()));
        outside.set_attribute("data-rid", &id.0.to_string());
        root.append_child(&outside);
        root
    })
    .size(VP.0, VP.1)
    .mount();
    Fixture { t, log }
}

fn wide() -> ContextMenu {
    ContextMenu {
        min_width: Some(200.0),
        ..Default::default()
    }
}

/// Whether the menu whose items start with `prefix` is shown.
fn shown(t: &TestApp, prefix: &str) -> bool {
    t.bounds(format!("#{prefix}-alpha").as_str()).width > 0.0
}

fn panel(t: &TestApp, nth: usize) -> ElementBounds {
    let all = t.query_all(".rinch-context-menu__dropdown");
    t.bounds(&all[nth])
}

fn focused_id(t: &TestApp) -> Option<String> {
    t.focused().and_then(|n| n.get_attribute("id"))
}

/// The element showing the keyboard focus ring.
fn ring_id(t: &TestApp) -> Option<String> {
    t.query(":focus-visible")
        .and_then(|n| n.get_attribute("id"))
}

/// Escape closes; the arrows, Home/End and first letters move the focus
/// among the items; Enter activates the focused one, which closes the menu.
#[test]
fn escape_closes_and_the_keyboard_walks_the_items() {
    let Fixture { mut t, log } = mount(wide, None);
    t.right_click(50.0, 50.0);
    assert!(
        shown(&t, "a"),
        "positive control: the right press opened it"
    );
    assert_eq!(ring_id(&t), None, "a pointer open selects nothing");
    t.press_key("ArrowDown");
    assert_eq!(focused_id(&t).as_deref(), Some("a-alpha"));
    assert_eq!(ring_id(&t).as_deref(), Some("a-alpha"), "and shows it");
    t.press_key("End");
    assert_eq!(focused_id(&t).as_deref(), Some("a-gamma"));
    t.press_key("Home");
    assert_eq!(focused_id(&t).as_deref(), Some("a-alpha"));
    // Two items start with B: the letter cycles between them.
    t.press_key("b");
    assert_eq!(focused_id(&t).as_deref(), Some("a-beta"));
    t.press_key("b");
    assert_eq!(focused_id(&t).as_deref(), Some("a-bravo"));
    t.press_key("Enter");
    assert_eq!(*log.borrow(), vec!["Bravo".to_string()]);
    assert!(!shown(&t, "a"), "an activated item closes the menu");

    t.right_click(50.0, 50.0);
    assert!(shown(&t, "a"));
    t.press_key("Escape");
    assert!(!shown(&t, "a"), "Escape closes it");
}

/// The menu key and Shift+F10 open the menu of the focused target with its
/// first item selected; Escape gives the focus back. Off, they do nothing.
#[test]
fn the_menu_key_opens_it_with_the_first_item_focused() {
    let Fixture { mut t, .. } = mount(wide, None);
    t.focus("#a-inner");
    t.press_key("ContextMenu");
    assert!(shown(&t, "a"), "the menu key opened it");
    assert_eq!(focused_id(&t).as_deref(), Some("a-alpha"));
    assert_eq!(
        ring_id(&t).as_deref(),
        Some("a-alpha"),
        "selected, as Chrome shows it"
    );
    t.press_key("Escape");
    assert!(!shown(&t, "a"));
    assert_eq!(focused_id(&t).as_deref(), Some("a-inner"), "focus returns");

    t.set_modifiers(ModifierState {
        shift: true,
        ..ModifierState::default()
    });
    t.press_key("F10");
    t.set_modifiers(ModifierState::default());
    assert!(shown(&t, "a"), "Shift+F10 opened it");
    assert_eq!(focused_id(&t).as_deref(), Some("a-alpha"));
    // Opened at the focused element's centre (#3342): (50, 15).
    let p = panel(&t, 0);
    assert!(
        (p.x - 50.0).abs() < 0.5 && (p.y - 15.0).abs() < 0.5,
        "{p:?}"
    );
    t.press_key("Escape");

    let Fixture { mut t, .. } = mount(
        || ContextMenu {
            open_on_menu_key: false,
            ..wide()
        },
        None,
    );
    t.focus("#a-inner");
    t.press_key("ContextMenu");
    assert!(!shown(&t, "a"), "open_on_menu_key: false");
    // A right press on the focused element keeps its focus.
    t.right_click(50.0, 15.0);
    assert!(shown(&t, "a"), "a right press still opens it");
    assert_eq!(
        focused_id(&t).as_deref(),
        Some("a-inner"),
        "and selects nothing"
    );
}

/// A right press elsewhere while open closes the menu and re-opens one at
/// the new point, on the new target; a left press outside only closes.
#[test]
fn a_right_press_elsewhere_reopens_there() {
    let Fixture { mut t, log } = mount(wide, Some(Box::new(wide)));
    t.right_click(50.0, 50.0);
    assert!(shown(&t, "a"));
    let p = panel(&t, 0);
    assert!(
        (p.x - 50.0).abs() < 0.5 && (p.y - 50.0).abs() < 0.5,
        "{p:?}"
    );

    // The same target, a new point: the same menu moves there.
    t.right_click(300.0, 120.0);
    assert!(shown(&t, "a"));
    let p = panel(&t, 0);
    assert!(
        (p.x - 300.0).abs() < 0.5 && (p.y - 120.0).abs() < 0.5,
        "{p:?}"
    );

    // Another target: that one's menu opens, this one's closes.
    t.right_click(500.0, 60.0);
    assert!(!shown(&t, "a") && shown(&t, "b"));
    let p = panel(&t, 1);
    assert!(
        (p.x - 500.0).abs() < 0.5 && (p.y - 60.0).abs() < 0.5,
        "{p:?}"
    );

    // A left press outside closes it and reaches nothing under it.
    t.click(100.0, 420.0);
    assert!(!shown(&t, "b"));
    assert!(log.borrow().is_empty(), "the dismissing press is consumed");
    t.click(100.0, 420.0);
    assert_eq!(
        *log.borrow(),
        vec!["outside".to_string()],
        "positive control"
    );

    let off = || ContextMenu {
        reopen_on_context_click: false,
        ..wide()
    };
    let Fixture { mut t, .. } = mount(off, Some(Box::new(off)));
    t.right_click(50.0, 50.0);
    t.right_click(500.0, 60.0);
    assert!(
        !shown(&t, "a") && !shown(&t, "b"),
        "off: the press only closes"
    );
}

/// Controlled: an open request asks `on_open`, which opens the menu through
/// the app's state; every close calls `on_close`. `on_open` returning false
/// cancels the open, and `disabled` opens nothing.
#[test]
fn controlled_mode_and_its_hooks() {
    let open = Rc::new(Cell::new(None::<Signal<bool>>));
    let asked: Rc<RefCell<Vec<(f32, f32)>>> = Rc::new(RefCell::new(Vec::new()));
    let allow = Rc::new(Cell::new(true));
    let closes = Rc::new(Cell::new(0));
    let (open_in, asked_in, allow_in, closes_in) =
        (open.clone(), asked.clone(), allow.clone(), closes.clone());
    let Fixture { mut t, .. } = mount(
        move || {
            let state = Signal::new(false);
            open_in.set(Some(state));
            ContextMenu {
                opened_fn: Some(Rc::new(move || state.get())),
                on_open: Some(ContextMenuOpenHook::new(move |x, y| {
                    asked_in.borrow_mut().push((x, y));
                    if allow_in.get() {
                        state.set(true);
                    }
                    allow_in.get()
                })),
                on_close: Some(Callback::new(move || {
                    closes_in.set(closes_in.get() + 1);
                    state.set(false);
                })),
                ..wide()
            }
        },
        None,
    );
    let state = open.get().unwrap();
    t.right_click(60.0, 70.0);
    assert_eq!(*asked.borrow(), vec![(60.0, 70.0)]);
    assert!(state.get() && shown(&t, "a"), "on_open opened it");
    t.press_key("Escape");
    assert_eq!(closes.get(), 1, "Escape asks on_close");
    assert!(!shown(&t, "a"));

    // The app's own state opens it too, at the last point asked.
    state.set(true);
    t.settle();
    assert!(shown(&t, "a"));
    t.click_on("#a-beta");
    assert_eq!(closes.get(), 2, "an item asks on_close");
    assert!(!shown(&t, "a"));

    allow.set(false);
    t.right_click(80.0, 90.0);
    assert_eq!(asked.borrow().len(), 2);
    assert!(!shown(&t, "a"), "on_open returning false cancels the open");

    // An app that keeps the menu open hears every item's close request.
    let heard = Rc::new(Cell::new(0));
    let heard_in = heard.clone();
    let Fixture { mut t, .. } = mount(
        move || ContextMenu {
            opened_fn: Some(Rc::new(|| true)),
            on_close: Some(Callback::new(move || heard_in.set(heard_in.get() + 1))),
            ..wide()
        },
        None,
    );
    t.click_on("#a-alpha");
    t.click_on("#a-beta");
    assert_eq!(heard.get(), 2, "each item asks on_close");

    // Uncontrolled, the answer alone decides.
    let allow = Rc::new(Cell::new(false));
    let allow_in = allow.clone();
    let Fixture { mut t, .. } = mount(
        move || ContextMenu {
            on_open: Some(ContextMenuOpenHook::new(move |_, _| allow_in.get())),
            ..wide()
        },
        None,
    );
    t.right_click(50.0, 50.0);
    assert!(!shown(&t, "a"), "on_open returning false cancels the open");
    allow.set(true);
    t.right_click(50.0, 50.0);
    assert!(shown(&t, "a"), "and true lets it open");

    let handle = ContextMenuHandle::new();
    let handle_in = handle.clone();
    let Fixture { mut t, .. } = mount(
        move || ContextMenu {
            disabled: true,
            handle: Some(handle_in),
            ..wide()
        },
        None,
    );
    t.right_click(50.0, 50.0);
    assert!(!shown(&t, "a"), "disabled opens nothing");
    assert!(!handle.open_at(50.0, 50.0), "not even from code");
    t.settle();
    assert!(!shown(&t, "a"));
}

/// One menu with no target, opened from code at a point.
#[test]
fn a_handle_opens_a_menu_with_no_target() {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let handle = ContextMenuHandle::new();
    let (log_in, handle_in) = (log.clone(), handle.clone());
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
        let list = items(scope, "h", &log_in);
        let menu = ContextMenu {
            handle: Some(handle_in),
            ..wide()
        };
        root.append_child(&menu.render(scope, &[list]));
        root
    })
    .size(VP.0, VP.1)
    .mount();
    assert!(!handle.is_open());
    assert!(handle.open_at(120.0, 140.0));
    t.settle();
    assert!(handle.is_open() && shown(&t, "h"));
    let p = panel(&t, 0);
    assert!(
        (p.x - 120.0).abs() < 0.5 && (p.y - 140.0).abs() < 0.5,
        "{p:?}"
    );
    t.click_on("#h-gamma");
    assert_eq!(*log.borrow(), vec!["Gamma".to_string()]);
    assert!(!handle.is_open());
    handle.open_at(10.0, 10.0);
    handle.close();
    t.settle();
    assert!(!shown(&t, "h"), "close() closes it");
}

/// The stacking level comes from the stylesheet, above Modal and
/// Notification, and `z_index` replaces it.
#[test]
fn the_z_index_is_a_stylesheet_variable_and_a_prop() {
    let Fixture { mut t, .. } = mount(wide, None);
    t.right_click(50.0, 50.0);
    let portal = t.query(".rinch-context-menu__portal").unwrap();
    assert_eq!(t.computed_style(&portal, "z-index").as_deref(), Some("400"));
    assert!(
        t.attribute(&portal, "style")
            .is_none_or(|s| !s.contains("z-index:")),
        "no inline z-index"
    );

    let Fixture { mut t, .. } = mount(
        || ContextMenu {
            z_index: Some(950),
            ..wide()
        },
        None,
    );
    t.right_click(50.0, 50.0);
    let portal = t.query(".rinch-context-menu__portal").unwrap();
    assert_eq!(t.computed_style(&portal, "z-index").as_deref(), Some("950"));
}

/// The menu flips by its measured size: a 300px menu at x = 600 in 800px
/// ends at the pointer (180px, the old assumed width, would have fitted);
/// a 128px-tall one at y = 400 in 600px hangs from the pointer (the old rule
/// flipped below 320px of room). `collision_padding` and `min_width` apply.
#[test]
fn it_flips_by_its_measured_size() {
    let Fixture { mut t, .. } = mount(
        || ContextMenu {
            min_width: Some(300.0),
            ..Default::default()
        },
        None,
    );
    t.right_click(600.0, 50.0);
    let p = panel(&t, 0);
    assert!((p.width - 300.0).abs() < 0.5, "min_width: {p:?}");
    assert!(
        (p.x + p.width - 600.0).abs() < 0.5,
        "ends at the pointer: {p:?}"
    );
    t.press_key("Escape");
    t.right_click(300.0, 400.0);
    let p = panel(&t, 0);
    assert!(p.height < 196.0, "premise: it fits below: {p:?}");
    assert!((p.y - 400.0).abs() < 0.5, "hangs from the pointer: {p:?}");
    t.press_key("Escape");
    // Too tall to fit below 560: stands on the pointer.
    t.right_click(300.0, 560.0);
    let p = panel(&t, 0);
    assert!((p.y + p.height - 560.0).abs() < 0.5, "stands on it: {p:?}");
    t.press_key("Escape");

    let Fixture { mut t, .. } = mount(
        || ContextMenu {
            collision_padding: Some(20.0),
            ..wide()
        },
        None,
    );
    // 10px from the corner is inside the 20px padding: the menu is kept 20px
    // from both edges.
    t.right_click(10.0, 10.0);
    let p = panel(&t, 0);
    assert!(
        (p.x - 20.0).abs() < 0.5 && (p.y - 20.0).abs() < 0.5,
        "{p:?}"
    );
    t.press_key("Escape");
    t.right_click(795.0, 300.0);
    let p = panel(&t, 0);
    assert!(
        (p.x + p.width - 780.0).abs() < 0.5,
        "and from the right: {p:?}"
    );
}

/// A script's focus move shows `:focus-visible` after a key press and not
/// after a pointer press, as in Chrome: the menus' arrow keys show their
/// selection, a click handler's focus shows no ring.
#[test]
fn a_script_focus_shows_the_ring_only_after_a_key() {
    let mut t = TestApp::builder(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let field = scope.create_element("div");
        field.set_attribute("id", "field");
        field.set_attribute("tabindex", "0");
        field.set_attribute("style", "width: 100px; height: 30px;");
        let button = scope.create_element("button");
        button.set_attribute("id", "go");
        button.set_attribute("style", "width: 100px; height: 30px;");
        let to = field.clone();
        let id = scope.register_handler(move || to.focus());
        button.set_attribute("data-rid", &id.0.to_string());
        root.append_child(&field);
        root.append_child(&button);
        root
    })
    .size(VP.0, VP.1)
    .mount();
    t.click_on("#go");
    assert_eq!(focused_id(&t).as_deref(), Some("field"), "positive control");
    assert_eq!(ring_id(&t), None, "a pointer press: no ring");

    t.focus("#go");
    t.press_key("Enter");
    assert_eq!(focused_id(&t).as_deref(), Some("field"));
    assert_eq!(
        ring_id(&t).as_deref(),
        Some("field"),
        "a key press: the ring"
    );

    // A pointer press after the keys is the last interaction again.
    t.click_on("#go");
    assert_eq!(focused_id(&t).as_deref(), Some("field"));
    assert_eq!(ring_id(&t), None, "a pointer press after a key: no ring");
}

/// What counts as the keyboard for a script's focus ring, as in Chromium: a
/// Ctrl/Alt/Meta chord does not, and a `focus()` on the element that already
/// holds the focus changes nothing (the key itself has rung it, #3749). (Which keys alone count, which `TestApp`
/// cannot press, is pinned in `app::focus_modality`'s unit tests, #3388.)
#[test]
fn chords_and_refocus_light_no_ring() {
    let nodes: Rc<RefCell<Vec<NodeHandle>>> = Rc::new(RefCell::new(Vec::new()));
    let nodes_in = nodes.clone();
    let mut t = TestApp::builder(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        for id in ["one", "two"] {
            let node = scope.create_element("div");
            node.set_attribute("id", id);
            node.set_attribute("tabindex", "0");
            node.set_attribute("style", "width: 100px; height: 30px;");
            root.append_child(&node);
            nodes_in.borrow_mut().push(node);
        }
        root
    })
    .size(VP.0, VP.1)
    .mount();
    let (one, two) = {
        let n = nodes.borrow();
        (n[0].clone(), n[1].clone())
    };
    t.click_on("#one");
    assert_eq!(focused_id(&t).as_deref(), Some("one"));

    t.set_modifiers(ModifierState {
        ctrl: true,
        ..ModifierState::default()
    });
    t.press_key("x");
    t.set_modifiers(ModifierState::default());
    two.focus();
    t.settle();
    assert_eq!(focused_id(&t).as_deref(), Some("two"), "positive control");
    assert_eq!(ring_id(&t), None, "a Ctrl chord is not the keyboard");
    t.click_on("#one");

    // A key rings the element that has the focus (#3749; Chrome 159: a
    // clicked `tabindex` div matches `:focus-visible` after `x`), and a
    // `focus()` where the focus is leaves it as it is.
    t.press_key("x");
    assert_eq!(ring_id(&t).as_deref(), Some("one"), "a key rings the focus");
    one.focus();
    t.settle();
    assert_eq!(
        ring_id(&t).as_deref(),
        Some("one"),
        "a focus() where the focus is changes nothing"
    );
    two.focus();
    t.settle();
    assert_eq!(
        ring_id(&t).as_deref(),
        Some("two"),
        "a key, then a move: the ring"
    );
}
