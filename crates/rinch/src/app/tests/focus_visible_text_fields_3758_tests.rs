//! A click on a text field, a `<select>` or editable content matches
//! `:focus-visible`, as in Chrome (#3758; Blink's
//! `MayTriggerVirtualKeyboard`, `rinch_dom::node::rings_on_any_focus`).
//!
//! Measured in Chrome 159 with trusted clicks, nothing focused and no key
//! pressed before: a text `<input>` (any text type, `readonly` too), a
//! `<textarea>`, a `<select>` and a `contenteditable` match; a checkbox and a
//! button do not. The text-entry components keep drawing no outline: each
//! styles its field on `:focus` with `outline: none` at a higher specificity
//! than the theme's `:focus-visible` ring, so only the ring's match is new.
//! The rich-text editor's container takes no `:focus` on desktop (#1126),
//! nor in Chrome, where the focus is on rinch-web's hidden capture
//! `<textarea>`, so it matches neither.

use super::hit_testing::painted_element_box;
use super::*;
use rinch_components::{ColorInput, ColorPicker, NumberInput, PasswordInput, TextInput, Textarea};
use rinch_core::Component;

const VP: (u32, u32) = (800, 600);

type Render = fn(&mut RenderScope) -> NodeHandle;

/// `render` alone, with the default theme and the component sheets loaded.
fn mount(render: Render) -> RinchApp {
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 400px; font-size: 16px; line-height: 20px");
        let node = render(scope);
        root.append_child(&node);
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    {
        let doc = app.doc.as_ref().unwrap();
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    app
}

fn event(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
}

/// A left click at the centre of the box of the node `selector` names, and
/// that node.
fn click(app: &mut RinchApp, selector: &str) -> u64 {
    let (id, (x, y, w, h)) = {
        let d = app.doc.as_ref().unwrap().borrow();
        let root = d.tree.root_id;
        let id = rinch_dom::query::query_first(&d.tree, root, selector)
            .unwrap_or_else(|| panic!("no {selector}"));
        (id, painted_element_box(&d.tree, id))
    };
    assert!(w > 0.0 && h > 0.0, "{selector} has a box");
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    let button = MouseButton::Left;
    event(app, PlatformEvent::MouseDown { x, y, button });
    event(app, PlatformEvent::MouseUp { x, y, button });
    id
}

/// Whether `id` has the DOM focus, matches `:focus-visible`, and the width
/// of the outline it draws.
fn state(app: &RinchApp, id: u64) -> (bool, bool, f32) {
    let d = app.doc.as_ref().unwrap().borrow();
    let root = d.tree.root_id;
    let ringed = rinch_dom::query::query_all(&d.tree, root, ":focus-visible").contains(&id);
    (
        d.tree.interaction.focused_node == Some(id),
        ringed,
        d.tree.get(id).unwrap().computed_style.outline_width,
    )
}

/// Plain elements under the theme: a click on a text field, a `<select>`
/// or a `contenteditable` draws the theme's 2px ring, as Chrome's
/// `:focus-visible` does; a click on a checkbox or a button does not.
#[test]
fn a_click_rings_text_fields_and_editable_content_under_the_theme() {
    const HTML: &str = r#"
        <input id="text" style="width: 150px; height: 20px">
        <input id="search" type="search" style="width: 150px; height: 20px">
        <input id="number" type="number" style="width: 150px; height: 20px">
        <input id="ro" readonly value="x" style="width: 150px; height: 20px">
        <textarea id="ta" style="width: 150px; height: 40px"></textarea>
        <select id="sel" style="width: 150px; height: 20px"><option>a</option></select>
        <div id="ce" contenteditable="true" style="width: 150px; height: 20px">ce</div>
        <input id="cb" type="checkbox" style="width: 16px; height: 16px">
        <button id="btn" style="width: 60px; height: 20px">b</button>
    "#;
    let cases = [
        ("#text", true),
        ("#search", true),
        ("#number", true),
        ("#ro", true),
        ("#ta", true),
        ("#sel", true),
        ("#ce", true),
        ("#cb", false),
        ("#btn", false),
    ];
    for (selector, want) in cases {
        let mut app = mount(|s| {
            let root = s.create_element("div");
            root.set_inner_html(HTML);
            root
        });
        let id = click(&mut app, selector);
        let (focused, ringed, outline) = state(&app, id);
        assert!(focused, "{selector}: a click focuses it");
        assert_eq!(ringed, want, "{selector}: :focus-visible after a click");
        let ring = if want { 2.0 } else { 0.0 };
        assert_eq!(outline, ring, "{selector}: the theme's ring");
        // A press on nothing focusable blurs it; the ring goes with the focus.
        event(
            &mut app,
            PlatformEvent::MouseDown {
                x: 790.0,
                y: 590.0,
                button: MouseButton::Left,
            },
        );
        event(
            &mut app,
            PlatformEvent::MouseUp {
                x: 790.0,
                y: 590.0,
                button: MouseButton::Left,
            },
        );
        assert_eq!(state(&app, id), (false, false, 0.0), "{selector}: blurred");
    }
}

/// The text-entry components: a click focuses the field and matches
/// `:focus-visible` now, and the field still draws no outline (each one's
/// `:focus { outline: none }` outranks the theme's ring).
#[test]
fn the_text_entry_components_draw_no_outline_on_a_click() {
    let cases: [(&str, Render); 6] = [
        ("TextInput", |s| TextInput::default().render(s, &[])),
        ("Textarea", |s| Textarea::default().render(s, &[])),
        ("NumberInput", |s| NumberInput::default().render(s, &[])),
        ("PasswordInput", |s| PasswordInput::default().render(s, &[])),
        ("ColorInput", |s| ColorInput::default().render(s, &[])),
        ("ColorPicker", |s| {
            ColorPicker {
                with_input: true,
                ..Default::default()
            }
            .render(s, &[])
        }),
    ];
    let fields = [
        ".rinch-text-input__input",
        ".rinch-textarea__input",
        ".rinch-number-input__input",
        ".rinch-password-input__input",
        ".rinch-color-input__input",
        ".rinch-color-picker__hex-input",
    ];
    for ((name, render), field) in cases.into_iter().zip(fields) {
        let mut app = mount(render);
        let id = click(&mut app, field);
        let (focused, ringed, outline) = state(&app, id);
        assert!(focused, "{name}: a click focuses {field}");
        assert!(
            ringed,
            "{name}: {field} matches :focus-visible, as in Chrome"
        );
        assert_eq!(outline, 0.0, "{name}: {field} draws no outline");
    }
}

/// The rich-text editor's container takes no `:focus` (#1126), so a click
/// gives it the keyboard and no `:focus-visible` ring, as rinch-web's
/// container has none in Chrome.
#[cfg(feature = "windowing")]
#[test]
fn a_click_on_the_editor_rings_nothing() {
    let mut app = mount(|s| {
        let handle = crate::editor::create_editor();
        handle.load_html("<p>Hello there</p>");
        let container = crate::editor::Editor {
            editor: Some(handle),
            ..Default::default()
        }
        .render(s, &[]);
        container.set_attribute("style", "width: 300px; height: 100px");
        container.set_attribute("id", "ed");
        container
    });
    let id = click(&mut app, "#ed");
    assert_eq!(
        app.focus_target,
        FocusTarget::Editor(id),
        "the editor has the keyboard"
    );
    let d = app.doc.as_ref().unwrap().borrow();
    let root = d.tree.root_id;
    assert!(
        rinch_dom::query::query_all(&d.tree, root, ":focus-visible").is_empty(),
        "nothing matches :focus-visible"
    );
    assert_eq!(d.tree.get(id).unwrap().computed_style.outline_width, 0.0);
}

/// `wants_keyboard()` reads the same predicate: a closed `<select>` the
/// pointer focused (a `FocusTarget::Node`, its popup closed by a pick) wants
/// its arrow keys, where a clicked button does not.
#[test]
fn a_pointer_focused_closed_select_is_a_key_consumer() {
    for (selector, want) in [("#sel", true), ("#btn", false)] {
        let mut app = mount(|s| {
            let root = s.create_element("div");
            root.set_inner_html(
                r#"<select id="sel"><option>a</option></select><button id="btn">b</button>"#,
            );
            root
        });
        let id = {
            let d = app.doc.as_ref().unwrap().borrow();
            rinch_dom::query::query_first(&d.tree, d.tree.root_id, selector).unwrap()
        };
        // The state a press and a pick leave: the DOM focus and a node
        // claim, with no ring flag set.
        app.set_focus_target(FocusTarget::Node(id));
        app.doc
            .as_ref()
            .unwrap()
            .borrow_mut()
            .update_focus(Some(id));
        assert_eq!(app.has_focused_key_consumer(), want, "{selector}");
    }
}
