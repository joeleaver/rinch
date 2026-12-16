//! `Textarea { autosize: true }` grows with its wrapped lines (#3203).
//!
//! Before, `autosize` only recomputed `rows` from the value's `\n` count, so a
//! paragraph typed without newlines wrapped onto many lines in a control that
//! stayed `min_rows` tall and clipped the rest. The component now sets
//! `field-sizing: content`, which rinch-dom sizes by the text as laid out.
//! These mount the real component under the real theme and component
//! stylesheets (as `textarea_max_rows_tests.rs` does) and check that every
//! line is inside the box (`scrollHeight == clientHeight`) until `max_rows`,
//! and that it follows value and width changes.
//!
//! Fonts come from the host here, so nothing pins a horizontal number: each
//! check compares the control with itself (its scroll extent, its own
//! one-line height).

use super::*;

use rinch_components::textarea::Textarea;
use rinch_core::dom::{DomScroll, NodeId};
use rinch_core::{Component, Signal};

/// The issue's draft: no newline, long enough to wrap many times at 400px.
fn draft() -> String {
    "A draft long enough to wrap over several lines of the text box, though it \
     has no newline in it at all, as a person writes a paragraph."
        .repeat(2)
}

/// Mount `build`'s tree at `width` under the real theme and component
/// stylesheets.
fn mount(width: f32, build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) -> RinchApp {
    let mut app = RinchApp::new(build);
    app.mount_component(width, 600.0);
    {
        let doc = app.doc.as_ref().expect("a mounted document");
        let mut d = doc.borrow_mut();
        d.load_css(&rinch_theme::generate_theme_css(
            &rinch_theme::Theme::default(),
        ));
        d.load_css(&rinch_components::generate_component_css());
        d.recompute_all_styles_full();
    }
    app.resolve_and_repaint(width, 600.0);
    app
}

/// The `.rinch-textarea__input`'s id.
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

/// The height the control gives its text: `clientHeight` is the padding box
/// (#3212), so this is it less the top and bottom padding.
fn text_height(app: &RinchApp) -> f64 {
    let id = field(app);
    let doc = app.doc.as_ref().expect("a mounted document");
    let d = doc.borrow();
    let cs = &d.tree.get(id.0).expect("laid out").computed_style;
    let padding = cs.padding_top.to_px() + cs.padding_bottom.to_px();
    d.client_height(id) - padding as f64
}

fn autosized(value: impl Fn() -> String + 'static) -> Textarea {
    let value: std::rc::Rc<dyn Fn() -> String> = std::rc::Rc::new(value);
    Textarea {
        autosize: true,
        min_rows: Some(1),
        max_rows: Some(10),
        value_fn: Some(value),
        ..Default::default()
    }
}

/// The issue's minimal case (#3203): a wrapped draft in a 400px window. It
/// was one row tall (client 16, scroll 210); every line now fits.
#[test]
fn a_wrapped_draft_grows_the_control_to_its_lines() {
    let app = mount(400.0, |scope| autosized(draft).render(scope, &[]));
    let (_, client, scroll) = metrics(&app);
    assert!(
        scroll <= client + 1.0,
        "every wrapped line is inside the box: client {client}, scroll {scroll}"
    );
    let one = mount(400.0, |scope| autosized(|| "x".into()).render(scope, &[]));
    let (one_h, ..) = metrics(&one);
    let (lines, one_line) = (text_height(&app), text_height(&one));
    assert!(
        lines > 3.0 * one_line,
        "the draft wraps to more than three lines: {lines} vs one line {one_line}"
    );
    // `min_rows: 1` is one line: the size step's 80px floor does not apply.
    assert!(one_h < 50.0, "one line plus padding and border: {one_h}");
}

/// Typing grows it, deleting shrinks it, and past `max_rows` the text
/// scrolls inside.
#[test]
fn it_follows_the_value_and_scrolls_past_max_rows() {
    let value = Signal::new(String::from("x"));
    let mut app = mount(400.0, move |scope| {
        autosized(move || value.get()).render(scope, &[])
    });
    let (one_h, one_client, _) = metrics(&app);
    let one_line = text_height(&app);

    value.set(draft());
    app.resolve_and_repaint(400.0, 600.0);
    let (grown, client, scroll) = metrics(&app);
    assert!(grown > one_h, "the draft grew it: {grown} vs {one_h}");
    assert!(scroll <= client + 1.0, "client {client}, scroll {scroll}");

    value.set(draft().repeat(4));
    app.resolve_and_repaint(400.0, 600.0);
    let (_, client, scroll) = metrics(&app);
    // `max_rows`' cap is 10 of the control's own lines, its font's at
    // `line-height: normal` (#3720), the lines its text is laid out in; it
    // was 10 lines of `1.2em`, 168 where ten laid-out lines were 170. The
    // client box adds the padding around them.
    assert_eq!(
        text_height(&app),
        10.0 * one_line,
        "capped at max_rows (client {client}, one line {one_client})"
    );
    assert!(scroll > client + one_client, "the rest scrolls: {scroll}");

    value.set(String::from("x"));
    app.resolve_and_repaint(400.0, 600.0);
    assert_eq!(metrics(&app).0, one_h, "and shrinks back to one line");
}

/// A narrower window wraps more lines, and the control grows to hold them.
#[test]
fn a_narrower_window_wraps_more_and_grows() {
    let mut app = mount(700.0, |scope| autosized(draft).render(scope, &[]));
    let (wide, _, _) = metrics(&app);
    app.resize_layout(331, 600);
    app.resolve_and_repaint(331.0, 600.0);
    let (narrow, client, scroll) = metrics(&app);
    assert!(
        narrow > wide,
        "331px wraps more than 700px: {narrow} vs {wide}"
    );
    assert!(scroll <= client + 1.0, "client {client}, scroll {scroll}");
}

/// Click into the control, as a person does before typing.
fn click_into(app: &mut RinchApp, width: u32) {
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
        app.handle_event(ev, (width, 600), 1.0);
    }
    app.resolve_and_repaint(width as f32, 600.0);
}

/// Type `text` one key at a time through the shell's key path, a frame
/// after each key, as the desktop event loop does.
fn type_keys(app: &mut RinchApp, width: u32, text: &str) {
    let mut buf = [0u8; 4];
    for ch in text.chars() {
        app.handle_event(
            PlatformEvent::KeyDown {
                key: if ch == ' ' {
                    KeyCode::Space
                } else {
                    KeyCode::Other
                },
                logical_key: None,
                text: Some(ch.encode_utf8(&mut buf).to_owned()),
                modifiers: Modifiers::default(),
                repeat: KeyRepeat::Unknown,
            },
            (width, 600),
            1.0,
        );
        app.resolve_and_repaint(width as f32, 600.0);
    }
}

/// The control the issue measured (#3256): controlled by `value_fn` and
/// `oninput`, as Postrinch's composer is.
fn controlled(value: Signal<String>) -> Textarea {
    Textarea {
        oninput: Some(rinch_core::events::InputCallback::new(move |v: String| {
            value.set(v)
        })),
        ..autosized(move || value.get())
    }
}

/// Typing into a focused content-sized textarea grows it with each wrapped
/// line, with focus staying put (#3256). The keystroke's `value` write goes
/// around `set_attribute`, and the controlled field's `value_fn` echo is the
/// same value, so nothing queued the re-measure: the box stayed one row tall
/// and grew only when a focus change restyled it.
#[test]
fn typing_grows_a_controlled_field_while_it_keeps_focus() {
    let value = Signal::new(String::new());
    let mut app = mount(400.0, move |scope| controlled(value).render(scope, &[]));
    let (one_h, ..) = metrics(&app);
    click_into(&mut app, 400);

    type_keys(&mut app, 400, &draft());
    assert_eq!(value.get(), draft(), "every key reached the field");
    let (grown, client, scroll) = metrics(&app);
    assert!(grown > one_h, "typing grew it: {grown} vs one row {one_h}");
    assert!(
        scroll <= client + 1.0,
        "every typed line is inside the box: client {client}, scroll {scroll}"
    );

    // And Backspace shrinks it back, still focused.
    let backspaces = draft().chars().count() - 1;
    for _ in 0..backspaces {
        app.handle_event(
            PlatformEvent::KeyDown {
                key: KeyCode::Backspace,
                logical_key: None,
                text: None,
                modifiers: Modifiers::default(),
                repeat: KeyRepeat::Unknown,
            },
            (400, 600),
            1.0,
        );
    }
    app.resolve_and_repaint(400.0, 600.0);
    assert_eq!(value.get().chars().count(), 1);
    assert_eq!(metrics(&app).0, one_h, "deleting shrank it to one row");
}

/// An uncontrolled field (no `value_fn`) grows as it is typed into too.
#[test]
fn typing_grows_an_uncontrolled_field() {
    let mut app = mount(400.0, |scope| {
        Textarea {
            autosize: true,
            min_rows: Some(1),
            max_rows: Some(10),
            ..Default::default()
        }
        .render(scope, &[])
    });
    let (one_h, ..) = metrics(&app);
    click_into(&mut app, 400);
    type_keys(&mut app, 400, &draft());
    let (grown, client, scroll) = metrics(&app);
    assert!(grown > one_h, "typing grew it: {grown} vs one row {one_h}");
    assert!(scroll <= client + 1.0, "client {client}, scroll {scroll}");
}
