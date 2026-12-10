//! `Textarea { autosize: true }` restyled by its app (#3264): its `min_rows`
//! floor and `max_rows` cap are lines inside the field's **own** padding and
//! border, and the app's own `min-height` still applies.
//!
//! Before, the component wrote both as an inline `calc(1.2em * N +
//! 2 * var(--rinch-spacing-sm) + 2px)`: the stylesheet's default padding.
//! Postrinch's composer (`border: none; padding: 2px 0 6px; min-height:
//! 24px`, 14px text) was 43px empty instead of one line's 24.8, and its ten
//! line cap showed 11.1 lines. These mount the real component under the real
//! theme and component stylesheets plus the app's rule, and type into it
//! through the shell's key path a frame per key, as the desktop loop does.

use super::*;

use rinch_components::textarea::Textarea;
use rinch_core::Component;
use rinch_core::dom::{DomScroll, NodeId};

/// One line of the composer's 14px text at `line-height: 1.2`.
const LINE: f32 = 14.0 * 1.2;

/// Postrinch's composer rule (#3264), with `extra` appended.
fn composer_css(extra: &str) -> String {
    format!(
        ".composer .rinch-textarea__input {{ border: none; padding: 2px 0 6px; \
         min-height: 24px; font-size: 14px; line-height: 1.2; {extra} }}"
    )
}

/// Mount a `.composer` holding `textarea` at 400x600 under the theme, the
/// component stylesheet and then the app's `css`.
fn mount(css: String, textarea: Textarea) -> RinchApp {
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let wrap = scope.create_element("div");
        wrap.set_attribute("class", "composer");
        wrap.append_child(&textarea.render(scope, &[]));
        wrap
    });
    app.mount_component(400.0, 600.0);
    {
        let doc = app.doc.as_ref().expect("a mounted document");
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.load_css(&css);
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(400.0, 600.0);
    app
}

fn field(app: &RinchApp) -> NodeId {
    let doc = app.doc.as_ref().expect("a mounted document");
    let d = doc.borrow();
    d.tree
        .nodes
        .iter()
        .find(|(_, n)| {
            n.attributes()
                .get("class")
                .is_some_and(|c| c.split_whitespace().any(|w| w == "rinch-textarea__input"))
        })
        .map(|(id, _)| NodeId(id))
        .expect("the control renders")
}

/// `(height, clientHeight, scrollHeight)` of the control.
fn metrics(app: &RinchApp) -> (f32, f64, f64) {
    let id = field(app);
    let doc = app.doc.as_ref().expect("a mounted document");
    let d = doc.borrow();
    let h = d.tree.get(id.0).expect("laid out").layout.height;
    (h, d.client_height(id), d.scroll_height(id))
}

fn composer(min_rows: u32) -> Textarea {
    Textarea {
        autosize: true,
        min_rows: Some(min_rows),
        max_rows: Some(10),
        ..Default::default()
    }
}

/// Click into the control, as a person does before typing.
fn click_into(app: &mut RinchApp) {
    let id = field(app).0;
    let (x, y) = {
        let d = app.doc.as_ref().expect("a mounted document").borrow();
        let (ax, ay, w, h) = painted_element_box(&d.tree, id);
        (ax + w / 2.0, ay + h / 2.0)
    };
    for ev in [
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
    ] {
        app.handle_event(ev, (400, 600), 1.0);
    }
    app.resolve_and_repaint(400.0, 600.0);
}

/// Press `key` (with `text`) through the shell's key path, then a frame.
fn press(app: &mut RinchApp, key: KeyCode, text: Option<&str>) {
    app.handle_event(
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: text.map(str::to_owned),
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Unknown,
        },
        (400, 600),
        1.0,
    );
    app.resolve_and_repaint(400.0, 600.0);
}

/// Type `n` lines (`x`, Enter, `x`, …) a key and a frame at a time.
fn type_lines(app: &mut RinchApp, n: usize) {
    for i in 0..n {
        if i > 0 {
            press(app, KeyCode::Enter, None);
        }
        press(app, KeyCode::Other, Some("x"));
    }
}

fn assert_near(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < 0.6, "{what}: got {got}, want {want}");
}

/// The issue's composer: empty, it is one line in its own 8px of padding
/// (24.8), not the default padding's 43; typed into, it grows a line at a
/// time; past ten lines it stops at exactly ten (176.0) and scrolls.
#[test]
fn the_restyled_composer_is_one_line_empty_and_ten_lines_full() {
    let mut app = mount(composer_css(""), composer(1));
    assert_near(metrics(&app).0, LINE + 8.0, "empty: one line and 8px");

    click_into(&mut app);
    type_lines(&mut app, 3);
    assert_near(metrics(&app).0, 3.0 * LINE + 8.0, "three typed lines");

    type_lines(&mut app, 1);
    press(&mut app, KeyCode::Enter, None);
    type_lines(&mut app, 9);
    let (h, client, scroll) = metrics(&app);
    assert_near(h, 10.0 * LINE + 8.0, "thirteen lines capped at ten");
    assert!(
        scroll > client + f64::from(LINE),
        "the rest scrolls inside: client {client}, scroll {scroll}"
    );
}

/// The floor follows the field's padding and border under `content-box`
/// too: three lines inside 5px of padding and a 3px border.
#[test]
fn the_floor_follows_a_content_box_field() {
    let css =
        composer_css("box-sizing: content-box; padding: 5px; border: 3px solid; min-height: 0");
    let app = mount(css, composer(3));
    assert_near(metrics(&app).0, 3.0 * LINE + 16.0, "three lines, 10 + 6");
}

/// An app's `min-height` above the floor wins; below it, the floor stays.
#[test]
fn the_app_min_height_applies_above_the_floor() {
    let above = mount(composer_css("min-height: 70px"), composer(2));
    assert_near(metrics(&above).0, 70.0, "the app's 70px border box");
    let below = mount(composer_css(""), composer(3));
    assert_near(
        metrics(&below).0,
        3.0 * LINE + 8.0,
        "the three-line floor over 24px",
    );
}
