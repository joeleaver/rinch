//! Read-only selection gestures as a browser has them: a double click
//! selects a word, a triple click the paragraph, Shift+click extends, Select
//! All takes all the text a selection is in, and a link inside selectable
//! text follows on a click but selects on a drag.

use super::text_selection_across_tests::{
    THREE, at, drag, highlighted, mount, node, press, release,
};
use super::*;
use rinch_core::{Component, InputCallback};
use std::cell::Cell;

const VP: (u32, u32) = (800, 600);
const SELECTABLE: &str = "user-select: text; font: 16px/20px sans-serif; width: 600px";

fn click(app: &mut RinchApp, p: (f32, f32), times: usize) {
    for _ in 0..times {
        press(app, p);
        release(app, p);
    }
}

fn modifiers(app: &mut RinchApp, m: Modifiers) {
    app.handle_event(PlatformEvent::ModifiersChanged(m), VP, 1.0);
}

/// A point in the word "paragraph" of `#a` ("first paragraph").
fn in_paragraph_word(app: &RinchApp) -> (f32, f32) {
    let (x, y) = at(app, "a", 0.0);
    (x + 60.0, y)
}

#[test]
fn a_double_click_selects_the_word_and_a_triple_click_the_paragraph() {
    let mut app = mount(THREE, SELECTABLE);
    let p = in_paragraph_word(&app);
    click(&mut app, p, 2);
    assert_eq!(app.text_selection_text().unwrap(), "paragraph");
    // The jitter after a click does not collapse it.
    drag(&mut app, (p.0 + 1.0, p.1));
    assert_eq!(app.text_selection_text().unwrap(), "paragraph");
    click(&mut app, p, 1);
    // To the start of the next paragraph, as Chrome's triple click (#2256).
    assert_eq!(app.text_selection_text().unwrap(), "first paragraph\n\n");
}

#[test]
fn shift_click_extends_the_selection_to_the_press() {
    let mut app = mount(THREE, SELECTABLE);
    {
        let p = at(&app, "a", 0.0);
        click(&mut app, p, 1);
    }
    // Far enough from the last press not to count as a second click.
    modifiers(
        &mut app,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    {
        let p = at(&app, "c", 0.99);
        click(&mut app, p, 1);
    }
    modifiers(&mut app, Modifiers::default());
    assert_eq!(highlighted(&app, "b"), Some((0, "second paragraph".len())));
    assert_eq!(
        app.text_selection_text().unwrap(),
        "first paragraph\n\nsecond paragraph\n\nthird paragraph"
    );
}

#[test]
fn select_all_takes_all_the_text_a_selection_is_in() {
    // A click in the text (an empty selection) is enough to go by.
    let mut app = mount(THREE, SELECTABLE);
    {
        let p = at(&app, "b", 0.3);
        click(&mut app, p, 1);
    }
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    modifiers(&mut app, ctrl);
    app.handle_event(
        PlatformEvent::KeyDown {
            key: KeyCode::KeyA,
            logical_key: None,
            text: None,
            modifiers: ctrl,
            repeat: KeyRepeat::Unknown,
        },
        VP,
        1.0,
    );
    assert_eq!(
        app.text_selection_text().unwrap(),
        "first paragraph\n\nsecond paragraph\n\nthird paragraph"
    );
}

/// Ctrl+A with no field focused and nothing selected takes the page's
/// selectable text, as Chrome 159 does for the same markup (#3985); an open
/// overlay that traps the focus is the page, and an open menu keeps the key.
#[test]
fn select_all_with_no_selection_takes_the_page() {
    const PAGE: &str = r#"<button id="button">Press</button>
        <div id="one" style="user-select: text"><p>one</p></div><p id="plain">plain</p>
        <div id="two" style="user-select: text"><p id="second">two</p><p style="user-select: none">none</p>
          <p style="visibility: hidden">hidden</p><p id="last">last</p></div>
        <div id="dialog" style="user-select: text; display: none"><p>in the dialog</p></div>"#;
    const ALL: Option<&str> = Some("one\n\ntwo\n\nlast");
    fn chord(app: &mut RinchApp, shift: bool) -> Option<String> {
        let ctrl = Modifiers {
            ctrl: true,
            shift,
            ..Modifiers::default()
        };
        app.handle_event(
            PlatformEvent::KeyDown {
                key: KeyCode::KeyA,
                logical_key: None,
                text: None,
                modifiers: ctrl,
                repeat: KeyRepeat::Fresh,
            },
            VP,
            1.0,
        );
        let text = app.text_selection_text();
        // The chord is used when it selected something.
        assert_eq!(app.key_down_unused(), text.is_none());
        text
    }
    fn style(app: &mut RinchApp, id: &str, style: &str) {
        let n = rinch_core::dom::NodeId(node(app, id));
        let doc = app.doc.clone().unwrap();
        doc.borrow_mut().set_attribute(n, "style", style);
        app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    }
    let page = || mount(PAGE, "font: 16px/20px sans-serif; width: 600px");
    // Runs of blank lines are the copy's own tests' concern.
    let lines = |text: Option<String>| {
        text.map(|t| {
            t.lines()
                .filter(|l| !l.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n\n")
        })
    };

    let mut app = page();
    assert_eq!(chord(&mut app, true), None, "Ctrl+Shift+A");
    assert_eq!(lines(chord(&mut app, false)).as_deref(), ALL);
    assert_eq!(lines(chord(&mut app, false)).as_deref(), ALL, "again");
    // Its last text gone (a virtual list's row), the rest stays selected and
    // highlighted.
    let last = rinch_core::dom::NodeId(node(&app, "last"));
    app.doc.clone().unwrap().borrow_mut().remove_node(last);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    assert!(highlighted(&app, "second").is_some(), "the highlight went");
    assert_eq!(
        lines(app.text_selection_text()).as_deref(),
        Some("one\n\ntwo")
    );
    // A press on plain content clears it.
    let plain = at(&app, "plain", 0.01);
    click(&mut app, plain, 1);
    assert_eq!(app.text_selection_text(), None);

    // With a button focused too, as in Chrome.
    let mut app = page();
    let button = node(&app, "button");
    app.set_focus_target(FocusTarget::Node(button));
    assert_eq!(lines(chord(&mut app, false)).as_deref(), ALL, "button");

    // An open dialog: its own text, whatever was selected behind it.
    let two = at(&app, "last", 0.01);
    click(&mut app, two, 1);
    style(&mut app, "dialog", "user-select: text; display: block");
    let dialog = rinch_core::dom::NodeId(node(&app, "dialog"));
    let doc = app.doc.clone().unwrap();
    doc.borrow_mut()
        .set_attribute(dialog, "data-trap-focus", "");
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    assert_eq!(chord(&mut app, false).as_deref(), Some("in the dialog"));
    // Closed again, the page is the page, without the dialog's text.
    doc.borrow_mut().remove_attribute(dialog, "data-trap-focus");
    style(&mut app, "dialog", "user-select: text; display: none");
    assert_eq!(lines(chord(&mut app, false)).as_deref(), ALL, "closed");

    // An open menu, and an app's own handler, keep the page from the key.
    let mut app = page();
    let doc: Rc<RefCell<dyn rinch_core::dom::DomDocument>> = app.doc.clone().unwrap();
    let one = rinch_core::dom::NodeId(node(&app, "one"));
    let root = rinch_core::dom::NodeHandle::new(one, Rc::downgrade(&doc));
    let menu = rinch_core::push_popup_key_handler(&root, |_| rinch_core::PopupKeyAnswer::Pass);
    assert_eq!(chord(&mut app, false), None, "a menu is open");
    drop(menu);
    let heard = rinch_core::on_app_key(|k| k.is_down() && k.ctrl && k.key == "a");
    app.handle_event(
        PlatformEvent::KeyDown {
            key: KeyCode::KeyA,
            logical_key: None,
            text: None,
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
            repeat: KeyRepeat::Fresh,
        },
        VP,
        1.0,
    );
    assert_eq!(app.text_selection_text(), None, "the app took it");
    heard.remove();
    assert_eq!(lines(chord(&mut app, false)).as_deref(), ALL);
}

/// A key chord with the primary modifier, through the event path.
fn ctrl(app: &mut RinchApp, key: KeyCode) {
    app.handle_event(
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: None,
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
            repeat: KeyRepeat::Fresh,
        },
        VP,
        1.0,
    );
}

/// After Ctrl+A the page stays selected whole whatever becomes of its content,
/// where a drag's selection goes with its text (Chrome 159, by its highlight
/// and its copy).
#[test]
fn a_page_selected_whole_stays_whole_and_a_drag_does_not() {
    const PAGE: &str = r#"<div id="box"><p id="a">old one</p><p id="b">old two</p></div>"#;
    fn put(app: &mut RinchApp, html: &str) {
        let n = rinch_core::dom::NodeId(node(app, "box"));
        let doc: Rc<RefCell<dyn rinch_core::dom::DomDocument>> = app.doc.clone().unwrap();
        rinch_core::dom::NodeHandle::new(n, Rc::downgrade(&doc)).set_inner_html(html);
        app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    }
    const NEW: &str = r#"<p id="c">new one</p><p id="d">new two</p>"#;
    let mut app = mount(PAGE, SELECTABLE);
    ctrl(&mut app, KeyCode::KeyA);
    put(&mut app, NEW);
    assert_eq!(
        app.text_selection_text().as_deref(),
        Some("new one\n\nnew two")
    );
    assert!(highlighted(&app, "c").is_some() && highlighted(&app, "d").is_some());
    // Text added after the end, both ends standing.
    let n = rinch_core::dom::NodeId(node(&app, "box"));
    let doc: Rc<RefCell<dyn rinch_core::dom::DomDocument>> = app.doc.clone().unwrap();
    let p = {
        let mut d = doc.borrow_mut();
        let p = d.create_element("p");
        d.set_attribute(p, "id", "e");
        let t = d.create_text("end");
        d.append_child(p, t);
        d.append_child(n, p);
        p
    };
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    assert!(highlighted(&app, "e").is_some(), "text was added");
    doc.borrow_mut().remove_node(p);
    // Nothing for a frame (a route loading), then text again.
    put(&mut app, "");
    assert_eq!(app.text_selection_text(), None);
    put(&mut app, NEW);
    assert_eq!(
        app.text_selection_text().as_deref(),
        Some("new one\n\nnew two")
    );

    let mut app = mount(PAGE, SELECTABLE);
    let (from, to) = (at(&app, "a", 0.0), at(&app, "b", 0.5));
    press(&mut app, from);
    drag(&mut app, to);
    release(&mut app, to);
    assert!(app.text_selection_text().is_some());
    put(&mut app, NEW);
    assert_eq!(app.text_selection_text(), None, "the drag's");
    assert_eq!(highlighted(&app, "c"), None);
}

/// One selection: whatever way a field or editor gets the keyboard, the page's
/// goes; what has no selection of its own leaves it; and selecting page text
/// takes the keyboard from an editor (Chrome 159).
#[cfg(feature = "clipboard")]
#[test]
fn the_page_and_a_field_never_both_have_a_selection() {
    let _lock = super::text_context_menu_tests::clipboard_lock();
    let editor = crate::editor::create_editor();
    assert!(editor.load_html("<p>edited</p>"));
    let surface = crate::render_surface::create_render_surface();
    let (ed, sf) = (editor.clone(), surface.clone());
    let editor_id = Rc::new(Cell::new(0));
    let eid = editor_id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", SELECTABLE);
        let html = scope.create_element("div");
        html.set_inner_html(
            r#"<p id="a">page text</p><button id="button" style="display: block">Press</button>
               <input id="input" value="field" style="display: block; width: 200px; height: 30px">
               <p id="kept" data-nofocus>kept out</p><p id="clicked">clicked text</p>"#,
        );
        root.append_child(&html);
        let host = ed.mount(scope);
        host.set_attribute("style", "width: 400px; height: 60px");
        eid.set(host.node_id().0);
        root.append_child(&host);
        let canvas = crate::render_surface::RenderSurface {
            surface: Some(sf.clone()),
            ..Default::default()
        };
        let canvas = canvas.render(scope, &[]);
        canvas.set_attribute("style", "display: block; width: 100px; height: 40px");
        root.append_child(&canvas);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let editor_id = editor_id.get();
    let (button, input) = (node(&app, "button"), node(&app, "input"));
    // An app's click handler, as a message in a list has.
    let clicked = rinch_core::dom::NodeId(node(&app, "clicked"));
    let doc = app.doc.clone().unwrap();
    let rid = rinch_core::events::register_handler(Rc::new(|| {}));
    doc.borrow_mut()
        .set_attribute(clicked, "data-rid", &rid.0.to_string());

    fn center(app: &RinchApp, id: u64) -> (f32, f32) {
        let d = app.doc.as_ref().unwrap().borrow();
        let (x, y, w, h) = super::hit_testing::painted_element_box(&d.tree, id);
        (x + w / 2.0, y + h / 2.0)
    }
    let tab = |app: &mut RinchApp| {
        app.handle_event(
            PlatformEvent::KeyDown {
                key: KeyCode::Tab,
                logical_key: None,
                text: None,
                modifiers: Modifiers::default(),
                repeat: KeyRepeat::Fresh,
            },
            VP,
            1.0,
        );
    };
    let copied = |app: &mut RinchApp| {
        rinch_clipboard::clear().unwrap();
        ctrl(app, KeyCode::KeyC);
        rinch_clipboard::paste_text().unwrap_or_default()
    };
    let select_page = |app: &mut RinchApp| {
        app.set_focus_target(FocusTarget::None);
        ctrl(app, KeyCode::KeyA);
        assert!(highlighted(app, "a").is_some(), "Ctrl+A took the page");
    };

    // Tab: past a button, which leaves the page selected, to the field.
    select_page(&mut app);
    app.set_focus_target(FocusTarget::Node(button));
    assert!(copied(&mut app).starts_with("page text"), "at a button");
    tab(&mut app);
    assert_eq!(app.focus_target, FocusTarget::Input(input));
    assert_eq!(highlighted(&app, "a"), None, "Tab to a field");
    ctrl(&mut app, KeyCode::KeyA);
    assert_eq!(copied(&mut app), "field");

    // A press, and `focus()` from code, in the field and in the editor.
    for id in [input, editor_id] {
        for by_press in [true, false] {
            select_page(&mut app);
            if by_press {
                let p = center(&app, id);
                click(&mut app, p, 1);
            } else {
                app.try_focus_input(id);
            }
            assert_ne!(app.focus_target, FocusTarget::None);
            assert_eq!(highlighted(&app, "a"), None, "{id} press {by_press}");
            assert_eq!(app.text_selection_text(), None);
        }
    }

    // A press on a button or a surface leaves the page selected.
    select_page(&mut app);
    let p = center(&app, button);
    click(&mut app, p, 1);
    assert!(
        copied(&mut app).starts_with("page text"),
        "a button pressed"
    );
    let canvas = {
        let d = doc.borrow();
        let is = |n: &rinch_dom::node::Node| n.attributes().contains_key("data-render-surface");
        d.tree.nodes.iter().find(|(_, n)| is(n)).unwrap().0
    };
    let p = center(&app, canvas);
    click(&mut app, p, 1);
    assert_eq!(app.focus_target, FocusTarget::Surface(surface.id()));
    assert!(copied(&mut app).starts_with("page text"), "a surface");

    // Page text selected while the editor has the keyboard: the press keeps
    // it there, the selection takes it. A `data-nofocus` text selects nothing.
    app.set_focus_target(FocusTarget::Editor(editor_id));
    let (from, to) = (at(&app, "kept", 0.0), at(&app, "kept", 0.05));
    press(&mut app, from);
    drag(&mut app, to);
    release(&mut app, to);
    assert_eq!(app.text_selection_text(), None, "data-nofocus");
    assert_eq!(app.focus_target, FocusTarget::Editor(editor_id));
    let (from, to) = (at(&app, "clicked", 0.0), at(&app, "clicked", 0.5));
    press(&mut app, from);
    assert_eq!(app.focus_target, FocusTarget::Editor(editor_id));
    drag(&mut app, to);
    release(&mut app, to);
    assert_eq!(app.focus_target, FocusTarget::None);
    assert_eq!(copied(&mut app), "clicked text");
}

/// An `HtmlView` holding a paragraph with a link in it; returns what its
/// `onlink` is given.
fn mail_with_a_link() -> (RinchApp, Rc<RefCell<Vec<String>>>) {
    let links: Rc<RefCell<Vec<String>>> = Rc::default();
    let l = links.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "font: 16px/20px sans-serif; width: 600px");
        let l = l.clone();
        let view = rinch_html::HtmlView {
            html: r#"<div>Read <a href="https://shop.example/">the whole story</a> online.</div>"#
                .into(),
            onlink: Some(InputCallback::new(move |href: String| {
                l.borrow_mut().push(href)
            })),
            ..Default::default()
        }
        .render(scope, &[]);
        view.set_attribute("id", "view");
        root.append_child(&view);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    (app, links)
}

#[test]
fn a_click_on_a_link_in_selectable_text_follows_it() {
    let (mut app, links) = mail_with_a_link();
    let (x, y) = at(&app, "view", 0.0);
    // "Read " is about 36px; the link text follows it.
    let on_link = (x + 70.0, y);
    press(&mut app, on_link);
    eprintln!(
        "held={} sel={:?}",
        app.held_link_click.is_some(),
        app.text_selection
            .as_ref()
            .map(|s| (s.ifc_node_id, s.anchor_offset, s.focus_offset))
    );
    assert!(links.borrow().is_empty(), "not yet: a drag would select");
    release(&mut app, on_link);
    assert_eq!(*links.borrow(), vec!["https://shop.example/".to_owned()]);
}

#[test]
fn a_drag_across_a_link_selects_it_and_follows_nothing() {
    let (mut app, links) = mail_with_a_link();
    let (x, y) = at(&app, "view", 0.0);
    press(&mut app, (x + 70.0, y));
    drag(&mut app, (x + 400.0, y));
    release(&mut app, (x + 400.0, y));
    assert!(
        links.borrow().is_empty(),
        "a drag selects; it follows nothing"
    );
    let text = app.text_selection_text().unwrap();
    assert!(text.contains("story") && text.contains("online"), "{text}");
}

/// A `<button>` with selectable text and a link in it, one of which (`on`, by
/// id) has an `onclick` that counts its clicks; returns the button's handle so
/// a test can disable it.
fn button_with_a_link(on: &'static str) -> (RinchApp, Rc<Cell<u32>>, NodeHandle) {
    let clicks = Rc::new(Cell::new(0));
    let button: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
    let (c, b) = (clicks.clone(), button.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", SELECTABLE);
        let btn = scope.create_element("button");
        btn.set_attribute("id", "btn");
        btn.set_attribute("style", SELECTABLE);
        let c = c.clone();
        let rid = scope.register_handler(move || c.set(c.get() + 1));
        let link = scope.create_element("a");
        link.set_attribute("href", "https://shop.example/");
        let handled = if on == "btn" { &btn } else { &link };
        handled.set_attribute("data-rid", &rid.0.to_string());
        link.append_child(&scope.create_text("the whole story"));
        btn.append_child(&link);
        root.append_child(&btn);
        *b.borrow_mut() = Some(btn);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let button = button.borrow_mut().take().unwrap();
    (app, clicks, button)
}

/// #3873: a click held for its release does not reach the control it was
/// pressed in if that is disabled before the release, as a press on a
/// disabled control does not. The link's own handler, inside the control, runs
/// (#3945, Chrome 159). Fails without the release's own walk.
#[test]
fn a_held_link_click_stops_at_a_control_disabled_before_release() {
    for (on, ran) in [("btn", 0), ("link", 1)] {
        let (mut app, clicks, button) = button_with_a_link(on);
        let (x, y) = at(&app, "btn", 0.0);
        let on_link = (x + 40.0, y);
        press(&mut app, on_link);
        assert!(
            app.held_link_click.is_some(),
            "the press holds the link's click"
        );
        button.set_attribute("disabled", "");
        release(&mut app, on_link);
        assert_eq!(clicks.get(), ran, "the handler on the {on}");
    }
}

/// The positive control for the test above: the same press and release with
/// the button left enabled follows the link.
#[test]
fn a_held_link_click_in_an_enabled_control_is_followed() {
    let (mut app, clicks, _button) = button_with_a_link("btn");
    let (x, y) = at(&app, "btn", 0.0);
    let on_link = (x + 40.0, y);
    press(&mut app, on_link);
    assert!(
        app.held_link_click.is_some(),
        "the press holds the link's click"
    );
    release(&mut app, on_link);
    assert_eq!(clicks.get(), 1);
}
