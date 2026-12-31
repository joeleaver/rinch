//! #3090: who hears a key while a menu is open: the menu, an app's
//! `on_app_key` listener, or a render surface in this root or another.

use super::*;
use rinch::render_surface::SurfaceEvent;

/// #3090: an app listener registered before the menu opened, taking every key,
/// hears only the keys the open menu has no use for; Enter on an item is left
/// to the browser's own activation (not `preventDefault`ed).
#[page_test]
fn an_open_menus_keys_are_not_an_app_listeners() {
    let open = dropdown("position: fixed; left: 20px; top: 20px;".into(), None);
    open.set(false);
    let listener = rinch_core::on_app_key(|k| {
        if k.is_down() {
            LOG.with(|l| l.borrow_mut().push(format!("app {}", k.key)));
        }
        true
    });
    key("ArrowDown");
    assert_eq!(log(), ["app ArrowDown"], "closed, the menu takes nothing");
    LOG.with(|l| l.borrow_mut().clear());

    open.set(true);
    for (k, prevented) in [("ArrowDown", true), ("Enter", false), ("Tab", false)] {
        assert_eq!(key(k), prevented, "{k}");
    }
    assert_eq!(focused_id(), "i-alpha");
    assert!(log().is_empty(), "the app heard {:?}", log());
    assert!(key("F5"));
    assert_eq!(log(), ["app F5"]);
    LOG.with(|l| l.borrow_mut().clear());
    assert!(key("Escape"));
    assert_eq!(log(), ["on_close"]);

    // A focused render surface inside the menu's panel comes before the menu,
    // one outside does not.
    let surface = rinch::render_surface::create_render_surface();
    surface.set_key_handler(|k| {
        LOG.with(|l| l.borrow_mut().push(format!("surface {}", k.key)));
        true
    });
    let canvas = doc().create_element("canvas").unwrap();
    canvas.set_id(&format!("rinch-surface-{}", surface.id()));
    rinch::render_surface::mount_render_surface(&surface);
    rinch::render_surface::set_focused_surface(Some(surface.id()));
    open.set(true);
    for (at, want) in [("panel", vec!["surface ArrowDown"]), ("body", vec![])] {
        let host = if at == "panel" {
            el(at)
        } else {
            doc().body().unwrap()
        };
        host.append_child(&canvas).unwrap();
        LOG.with(|l| l.borrow_mut().clear());
        assert!(key("ArrowDown"));
        assert_eq!(log(), want, "{at}");
    }
    canvas.remove();
    rinch::render_surface::set_focused_surface(None);
    rinch::render_surface::unregister_render_surface(surface.id());

    // The keyboard in another root of the page: the same rule.
    let (other, other_open) = other_root();
    for (at, hears) in [
        ("b-button", true),
        ("b-field", false),
        ("b-in-dialog", false),
        ("b-dialog-surface", false),
        ("b-surface", true),
    ] {
        open.set(false);
        el("b-dialog")
            .set_attribute("data-trap-focus", "false")
            .unwrap();
        let surface = at.ends_with("surface").then(|| hold_with_surface(at));
        if surface.is_none() {
            el(at).focus().unwrap();
        }
        open.set(true);
        // The dialog opens over the menu.
        el("b-dialog").set_attribute("data-trap-focus", "").unwrap();
        LOG.with(|l| l.borrow_mut().clear());
        key("a");
        let who = if surface.is_some() {
            "surface a"
        } else {
            "app a"
        };
        // An item picked closes the menu too.
        let first = log().into_iter().next();
        assert_eq!(
            first.as_deref(),
            Some(if hears { "Alpha" } else { who }),
            "{at}"
        );
        if let Some(surface) = surface {
            rinch::render_surface::set_focused_surface(None);
            rinch::render_surface::unregister_render_surface(surface.id());
        }
    }
    // Enter is the focused button's, and Escape its root's, as they were.
    open.set(false);
    el("b-button").focus().unwrap();
    open.set(true);
    LOG.with(|l| l.borrow_mut().clear());
    key("Enter");
    key("Escape");
    assert_eq!(log(), ["app Enter", "app Escape"]);
    assert!(open.get());
    key("ArrowDown");
    assert_eq!(focused_id(), "i-alpha");

    // A menu open in each: the most recently opened one's.
    for (a_last, want) in [(true, "i-alpha"), (false, "b-first")] {
        open.set(false);
        other_open.set(false);
        el("b-button").focus().unwrap();
        let (first, last) = if a_last {
            (other_open, open)
        } else {
            (open, other_open)
        };
        first.set(true);
        last.set(true);
        key("ArrowDown");
        assert_eq!(focused_id(), want);
    }
    other.unmount();
    listener.remove();
}

/// #3985: what is typed into a text field of the page around rinch is not an
/// open menu's, though the menu cannot name the field; a button of the page
/// keeps nothing from it.
#[page_test]
fn typing_in_the_page_around_is_not_an_open_menus() {
    let open = dropdown("position: fixed; left: 20px; top: 20px;".into(), None);
    let page = doc().create_element("div").unwrap();
    page.set_inner_html(
        "<input id='p-input'><input id='p-date' type='date'><textarea id='p-area'></textarea>\
         <div id='p-rich' contenteditable>rich</div><div id='p-host'></div>\
         <input id='p-check' type='checkbox'><button id='p-button'>B</button>",
    );
    doc().body().unwrap().append_child(&page).unwrap();
    let shadow = el("p-host")
        .attach_shadow(&web_sys::ShadowRootInit::new(web_sys::ShadowRootMode::Open))
        .unwrap();
    shadow.set_inner_html("<input>");
    let inner: web_sys::HtmlElement = shadow.first_element_child().unwrap().unchecked_into();
    for (at, menus) in [
        ("p-input", false),
        ("p-date", false),
        ("p-area", false),
        ("p-rich", false),
        ("p-host", false),
        ("p-check", true),
        ("p-button", true),
    ] {
        for k in ["ArrowDown", "Home", "a"] {
            // The menu closes when the focus leaves it, so it opens after.
            open.set(false);
            if at == "p-host" {
                inner.focus().unwrap();
            } else {
                el(at).focus().unwrap();
            }
            open.set(true);
            LOG.with(|l| l.borrow_mut().clear());
            assert_eq!(key(k), menus, "{k} in {at}");
            // Type-ahead picks the one item it matches.
            let picked = log().first().is_some_and(|l| l == "Alpha");
            assert_eq!(picked, menus && k == "a", "{k} in {at}");
        }
    }
    page.remove();
}

/// A second root: a button, a field, a surface's canvas, a dialog with a button
/// and a canvas, and a closed `DropdownMenu` of one item.
fn other_root() -> (RootHandle, Signal<bool>) {
    let open = Signal::new(false);
    let host = doc().create_element("div").unwrap();
    host.set_attribute(HOST_ATTR, "").unwrap();
    doc().body().unwrap().append_child(&host).unwrap();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |scope| {
        let mut make = |tag: &str, id: &str| {
            let node = scope.create_element(tag);
            node.set_attribute("id", id);
            node
        };
        let root = make("div", "b-root");
        let dialog = make("div", "b-dialog");
        dialog.append_child(&make("button", "b-in-dialog"));
        dialog.append_child(&make("canvas", "b-dialog-surface"));
        for (tag, id) in [
            ("button", "b-button"),
            ("input", "b-field"),
            ("canvas", "b-surface"),
        ] {
            root.append_child(&make(tag, id));
        }
        root.append_child(&dialog);
        let first = item(scope, "First", "b-first");
        let panel = DropdownMenuDropdown.render(scope, &[first]);
        let menu = DropdownMenu {
            opened_fn: Some(Rc::new(move || open.get())),
            ..Default::default()
        };
        root.append_child(&menu.render(scope, &[panel]));
        root
    });
    (root, open)
}

/// Give the keyboard to a new surface that takes every key, drawn on the canvas
/// `at`, as a press on it does: the browser's own focus is nowhere.
fn hold_with_surface(at: &str) -> rinch::render_surface::RenderSurfaceHandle {
    let surface = rinch::render_surface::create_render_surface();
    surface.set_key_handler(|k| {
        LOG.with(|l| l.borrow_mut().push(format!("surface {}", k.key)));
        true
    });
    el(at).set_id(&format!("rinch-surface-{}", surface.id()));
    rinch::render_surface::mount_render_surface(&surface);
    if let Some(active) = doc().active_element() {
        active
            .unchecked_into::<web_sys::HtmlElement>()
            .blur()
            .unwrap();
    }
    rinch::render_surface::set_focused_surface(Some(surface.id()));
    surface
}

/// A key's release goes to the surface that has the keyboard, unless a menu
/// took its press and the surface heard no repeat of it since. The menu is in
/// one root, a surface in the page and one in another root.
#[page_test]
fn a_release_goes_where_the_key_was_last_heard() {
    let open = dropdown("position: fixed; left: 20px; top: 20px;".into(), None);
    let (other, _) = other_root();
    let canvas = doc().create_element("canvas").unwrap();
    canvas.set_id("a-surface");
    doc().body().unwrap().append_child(&canvas).unwrap();
    let surfaces = ["a-surface", "b-surface"].map(|at| {
        let surface = hold_with_surface(at);
        surface.set_event_handler(|e| {
            let line = match e {
                SurfaceEvent::KeyDown(k) => format!("down {}", k.key),
                SurfaceEvent::KeyUp(k) => format!("up {}", k.key),
                _ => return,
            };
            LOG.with(|l| l.borrow_mut().push(line));
        });
        surface
    });
    // `z` matches no row, so the menu takes it and stays open.
    let table: [(&str, &[&str]); 9] = [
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
        (
            "open, down z, close, down y, up z, up y",
            &["down y", "up y"],
        ),
    ];
    for first in [0, 1] {
        for (steps, want) in table {
            open.set(false);
            rinch::render_surface::set_focused_surface(Some(surfaces[first].id()));
            LOG.with(|l| l.borrow_mut().clear());
            for step in steps.split(", ") {
                match step.split_once(' ') {
                    Some(("down", k)) => _ = key(k),
                    Some(("again", k)) => _ = key_event("keydown", k, true),
                    Some(("up", k)) => _ = key_event("keyup", k, false),
                    _ if step == "move" => {
                        rinch::render_surface::set_focused_surface(Some(surfaces[1 - first].id()))
                    }
                    _ => open.set(step == "open"),
                }
            }
            let heard: Vec<String> = log()
                .into_iter()
                .filter(|l| l.starts_with("down") || l.starts_with("up"))
                .collect();
            assert_eq!(heard, want, "{steps}, surface {first}");
        }
    }
    rinch::render_surface::set_focused_surface(None);
    for surface in surfaces {
        rinch::render_surface::unregister_render_surface(surface.id());
    }
    canvas.remove();
    other.unmount();
}
