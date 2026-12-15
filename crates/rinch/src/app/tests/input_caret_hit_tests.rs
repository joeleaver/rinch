//! Caret placement from a click inside a multi-line text field.
//!
//! A `<textarea>` between two blocks is laid out by an inline formatting
//! context, and the anonymous block box the IFC wraps it in clones the
//! *containing block's* computed style, padding included. Paint and hit testing
//! both add that content-box offset; the caret
//! arithmetic summed the parent chain and did not, so it measured the click
//! against a box one padding higher than the one on screen and put the caret a
//! line below the finger. Invisible in an `<input>` — there is only one line to
//! land on — which is why it survived every single-line text-input test.

use super::*;
use rinch_core::events::{InputCallback, register_input_handler};
use std::cell::Cell;
use std::ops::Range;

const VIEWPORT: (f32, f32) = (393.0, 852.0);

/// Six numbered lines. Distinct, and each one its own line in the layout.
const VALUE: &str = "line zero\nline one\nline two\nline three\nline four\nline five";

/// The app screen this was found on: a padded scrolling column with a note,
/// the field, and room under it. The padding is what the field's painted
/// origin picks up and a plain parent-chain sum does not.
fn mount_field() -> (RinchApp, u64) {
    let oninput_id = register_input_handler(InputCallback::new(|_| {}));
    let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let column = scope.create_element("div");
        column.set_attribute("style", "padding: 14px 22px 0; overflow-y: auto;");
        let note = scope.create_element("div");
        note.set_attribute("style", "font-size: 12px;");
        note.append_child(&scope.create_text("Chords over the words."));
        let field = scope.create_element("textarea");
        field.set_attribute(
            "style",
            "width: 100%; padding: 14px 15px; border: 1px solid #ccc; \
                 font-family: monospace; font-size: 13.5px; line-height: 1.5;",
        );
        field.set_attribute("rows", "12");
        field.set_attribute("value", VALUE);
        field.set_attribute("data-oninput", &oninput_id.0.to_string());
        let room = scope.create_element("div");
        room.set_attribute("style", "height: 320px;");
        column.append_child(&note);
        column.append_child(&field);
        column.append_child(&room);
        root.append_child(&column);
        id_in.set(Some(field.node_id().0));
        root
    });
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    (
        app,
        id.get().expect("the field's node id, captured at mount"),
    )
}

fn click(app: &mut RinchApp, x: f32, y: f32) {
    let window = (VIEWPORT.0 as u32, VIEWPORT.1 as u32);
    app.handle_event(
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        window,
        1.0,
    );
    app.handle_event(
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
        window,
        1.0,
    );
}

/// Where the painter puts the field's text: the origin of its first line box
/// and, per visual line, `(top, height, byte range)` relative to that origin.
///
/// Built with the builder and origin `paint_input_value` uses, against the
/// *document's* font context, so this is the geometry actually on screen on whatever machine
/// runs the test rather than a second guess at it.
#[allow(clippy::type_complexity)]
fn painted_lines(app: &mut RinchApp, id: u64) -> ((f32, f32), Vec<(f32, f32, Range<usize>)>) {
    let doc = app.doc.clone().expect("mounted");
    let mut d = doc.borrow_mut();
    // The painted box already carries the IFC content-box offset, which
    // this used to add on top of a plain parent-chain sum (#203).
    let (box_x, box_y, _, _) = painted_element_box(&d.tree, id);

    let mut layout_cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
    let d = &mut *d;
    let scroll = rinch_dom::form_control::field_scroll(&d.tree, &mut d.font_cx, &mut layout_cx, id);
    let node = d.tree.get(id).expect("the field");
    // Paint's own builder and origin (#827), not a copy of them: a copy
    // is what drifted from paint before (#320).
    let layout = rinch_dom::form_control::field_text_layout(
        node,
        VALUE,
        1.0,
        None,
        &mut d.font_cx,
        &mut layout_cx,
    );
    let (ox, oy) = rinch_dom::form_control::field_text_origin(node, &layout, 1.0, scroll);

    let lines = layout
        .lines()
        .map(|line| {
            let m = line.metrics();
            (m.content_block_min_coord, m.line_height, line.text_range())
        })
        .collect();
    ((box_x + ox, box_y + oy), lines)
}

/// The fault: a click on the middle of a painted line must put the caret on
/// *that* line. Before the fix every one of them landed a line low.
#[test]
fn a_click_lands_on_the_line_it_was_aimed_at() {
    let (mut app, field) = mount_field();
    let ((text_x, text_y), lines) = painted_lines(&mut app, field);
    assert_eq!(lines.len(), 6, "one visual line per source line");

    for (n, (top, height, range)) in lines.iter().enumerate() {
        click(&mut app, text_x + 2.0, text_y + top + height / 2.0);
        let caret = app
            .focused_input_state
            .as_ref()
            .expect("the click focused the field")
            .selection
            .head
            .0;
        assert!(
            range.contains(&caret) || (n + 1 == lines.len() && caret == range.end),
            "a click on line {n} ({range:?}) put the caret at {caret}, on line {:?}",
            lines.iter().position(|(_, _, r)| r.contains(&caret)),
        );
    }
}

/// The same field with nothing beside it is laid out as a block, picks up no
/// IFC offset, and must keep landing where it always did.
#[test]
fn a_field_outside_a_text_flow_still_lands_on_its_line() {
    let oninput_id = register_input_handler(InputCallback::new(|_| {}));
    let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let id_in = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let field = scope.create_element("textarea");
        field.set_attribute(
            "style",
            "width: 340px; padding: 14px 15px; font-family: monospace; font-size: 13.5px;",
        );
        field.set_attribute("rows", "12");
        field.set_attribute("value", VALUE);
        field.set_attribute("data-oninput", &oninput_id.0.to_string());
        root.append_child(&field);
        id_in.set(Some(field.node_id().0));
        root
    });
    app.mount_component(VIEWPORT.0, VIEWPORT.1);
    app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
    let field = id.get().expect("the field's node id");

    let ((text_x, text_y), lines) = painted_lines(&mut app, field);
    for (n, (top, height, range)) in lines.iter().enumerate() {
        click(&mut app, text_x + 2.0, text_y + top + height / 2.0);
        let caret = app
            .focused_input_state
            .as_ref()
            .expect("the click focused the field")
            .selection
            .head
            .0;
        assert!(
            range.contains(&caret) || (n + 1 == lines.len() && caret == range.end),
            "a click on line {n} ({range:?}) put the caret at {caret}"
        );
    }
}
