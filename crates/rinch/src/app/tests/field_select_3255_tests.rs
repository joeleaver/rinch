//! Mouse selection in a text field (#3255): a drag, a double and a triple
//! press and a Shift+press select in an `<input>` and a `<textarea>` as they
//! do in Chrome; before the fix every one of them only moved the caret.
//!
//! Every gesture goes through the desktop input path (`handle_event` with
//! `MouseDown` / `MouseMove` / `MouseUp` / `ModifiersChanged` /
//! `AboutToWait`), and is read back from the field's caret attributes
//! (`data-selection-start` is the anchor, `data-cursor-pos` the head). Presses
//! are aimed at a byte offset through the field's own caret geometry, so no
//! number here depends on glyph widths. Text is set in the bundled Inter.

use super::*;
use rinch_core::events::{InputCallback, register_input_handler};

const VP: (u32, u32) = (600, 400);
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

const BASE: &str = "display: block; box-sizing: border-box; margin: 0 0 10px 0; \
     border: 3px solid transparent; padding: 0 6px; font-size: 16px; \
     line-height: 20px; font-family: sans-serif";

const WORDS: &str = "hello world again";
/// About 470px of Inter at 16px: four times the narrow field's column.
const LONG: &str = "The quick brown fox jumps over the lazy dog, again and again!";
const PARAGRAPHS: &str = "first line\nsecond line\nthird";
const MANY_LINES: &str = "l0\nl1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9";

struct Page {
    app: RinchApp,
    /// `<input>` holding [`WORDS`], 300px wide.
    input: u64,
    /// `<input>` holding [`LONG`], 120px wide: it scrolls.
    narrow: u64,
    /// `<input type=password>` holding [`WORDS`].
    password: u64,
    /// `<textarea>` holding [`PARAGRAPHS`].
    textarea: u64,
    /// `<textarea>` three lines tall holding [`MANY_LINES`]: it scrolls.
    short: u64,
}

fn page() -> Page {
    let h = register_input_handler(InputCallback::new(|_| {}));
    let ids: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "padding: 0; margin: 0");
        let fields: [(&str, &str, &str, &str); 5] = [
            ("input", "text", WORDS, "width: 300px; height: 26px"),
            ("input", "text", LONG, "width: 120px; height: 26px"),
            ("input", "password", WORDS, "width: 300px; height: 26px"),
            ("textarea", "", PARAGRAPHS, "width: 300px; height: 66px"),
            ("textarea", "", MANY_LINES, "width: 300px; height: 60px"),
        ];
        for (tag, ty, value, size) in fields {
            let field = scope.create_element(tag);
            field.set_attribute("style", &format!("{BASE}; {size}"));
            if !ty.is_empty() {
                field.set_attribute("type", ty);
            }
            field.set_attribute("value", value);
            field.set_attribute("data-oninput", &h.0.to_string());
            root.append_child(&field);
            ids_in.borrow_mut().push(field.node_id().0);
        }
        root
    });
    app.register_app_font(AppFont::sans_serif(INTER));
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let ids = ids.borrow();
    Page {
        app,
        input: ids[0],
        narrow: ids[1],
        password: ids[2],
        textarea: ids[3],
        short: ids[4],
    }
}

fn ev(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
}

/// The window point of the caret at byte `offset` of field `id`, mid-line.
fn at(app: &mut RinchApp, id: u64, offset: usize) -> (f32, f32) {
    let doc = app.doc.clone().unwrap();
    let d = doc.borrow();
    let (x, y, _, h) = RinchApp::input_caret_rect_for_offset(
        &d.tree,
        &mut app.hit_test_font_cx,
        &mut app.hit_test_layout_cx,
        id,
        offset,
    )
    .expect("a laid-out field has a caret");
    (x, y + h / 2.0)
}

/// Forget the last press, so the next is a single click wherever it lands.
fn fresh(app: &mut RinchApp) {
    app.last_click_pos = (-1000.0, -1000.0);
}

fn down(app: &mut RinchApp, (x, y): (f32, f32)) {
    let button = MouseButton::Left;
    ev(app, PlatformEvent::MouseDown { x, y, button });
}

fn up(app: &mut RinchApp, (x, y): (f32, f32)) {
    let button = MouseButton::Left;
    ev(app, PlatformEvent::MouseUp { x, y, button });
}

fn move_to(app: &mut RinchApp, (x, y): (f32, f32)) {
    ev(app, PlatformEvent::MouseMove { x, y });
}

fn click(app: &mut RinchApp, p: (f32, f32)) {
    down(app, p);
    up(app, p);
}

fn shift(app: &mut RinchApp, on: bool) {
    let mods = Modifiers {
        shift: on,
        ..Modifiers::default()
    };
    ev(app, PlatformEvent::ModifiersChanged(mods));
}

/// The field's selection as `(anchor, head)`.
fn selection(app: &RinchApp, id: u64) -> (usize, usize) {
    let d = app.doc.as_ref().unwrap().borrow();
    let attr = |name: &str| -> usize {
        d.tree
            .get(id)
            .and_then(|n| n.attributes().get(name))
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| panic!("a focused field carries `{name}`"))
    };
    (attr("data-selection-start"), attr("data-cursor-pos"))
}

#[test]
fn a_drag_selects_from_the_press_to_the_pointer() {
    let mut p = page();
    let (app, id) = (&mut p.app, p.input);
    let (press, mid, end) = (at(app, id, 2), at(app, id, 5), at(app, id, 9));
    down(app, press);
    assert_eq!(selection(app, id), (2, 2), "a press places the caret");
    move_to(app, mid);
    move_to(app, end);
    assert_eq!(selection(app, id), (2, 9));
    up(app, end);
    // The release ends the drag: a move after it selects nothing more.
    let q = at(app, id, 14);
    move_to(app, q);
    assert_eq!(selection(app, id), (2, 9));

    // Backward: the head before the anchor.
    fresh(app);
    let (press, end) = (at(app, id, 9), at(app, id, 2));
    down(app, press);
    move_to(app, end);
    up(app, end);
    assert_eq!(selection(app, id), (9, 2));

    // A drag in a textarea crosses its lines.
    let id = p.textarea;
    fresh(app);
    let (press, end) = (at(app, id, 3), at(app, id, 15));
    down(app, press);
    move_to(app, end);
    up(app, end);
    assert_eq!(selection(app, id), (3, 15));
}

#[test]
fn a_double_click_selects_the_word_and_a_drag_after_it_extends_by_words() {
    let mut p = page();
    let (app, id) = (&mut p.app, p.input);
    // Inside "world" (6..11).
    let world = at(app, id, 8);
    click(app, world);
    down(app, world);
    assert_eq!(selection(app, id), (6, 11));
    // Into "again" (12..17): the whole word joins.
    let q = at(app, id, 14);
    move_to(app, q);
    assert_eq!(selection(app, id), (6, 17));
    // Back into "hello" (0..5): backward, from the far end of "world".
    let q = at(app, id, 2);
    move_to(app, q);
    assert_eq!(selection(app, id), (11, 0));
    let q = at(app, id, 2);
    up(app, q);

    // In a textarea, the word of the line pressed.
    let id = p.textarea;
    fresh(app);
    let second = at(app, id, 14);
    click(app, second);
    click(app, second);
    assert_eq!(selection(app, id), (11, 17), "\"second\"");
}

#[test]
fn a_triple_click_selects_the_input_and_the_textarea_paragraph() {
    let mut p = page();
    let (app, id) = (&mut p.app, p.input);
    let world = at(app, id, 8);
    click(app, world);
    click(app, world);
    click(app, world);
    assert_eq!(selection(app, id), (0, WORDS.len()));

    // A textarea's paragraph runs through its line break.
    let id = p.textarea;
    fresh(app);
    let second = at(app, id, 14);
    click(app, second);
    click(app, second);
    down(app, second);
    assert_eq!(selection(app, id), (11, 23), "\"second line\\n\"");
    // Dragging extends by paragraphs: into the last one, to the end.
    let q = at(app, id, 25);
    move_to(app, q);
    assert_eq!(selection(app, id), (11, PARAGRAPHS.len()));
    let q = at(app, id, 25);
    up(app, q);
}

#[test]
fn shift_click_extends_from_the_anchor() {
    let mut p = page();
    let (app, id) = (&mut p.app, p.input);
    let q = at(app, id, 2);
    click(app, q);
    fresh(app);
    shift(app, true);
    let q = at(app, id, 9);
    click(app, q);
    assert_eq!(selection(app, id), (2, 9));
    fresh(app);
    let q = at(app, id, 0);
    click(app, q);
    assert_eq!(selection(app, id), (2, 0), "the anchor stays where it was");
    shift(app, false);

    // After a double-click, Shift+click extends by words.
    fresh(app);
    let world = at(app, id, 8);
    click(app, world);
    click(app, world);
    assert_eq!(selection(app, id), (6, 11));
    fresh(app);
    shift(app, true);
    let q = at(app, id, 14);
    click(app, q);
    shift(app, false);
    assert_eq!(selection(app, id), (6, 17));

    // A Shift+press into a field not focused is a plain press.
    let id = p.textarea;
    fresh(app);
    shift(app, true);
    let q = at(app, id, 4);
    click(app, q);
    shift(app, false);
    assert_eq!(selection(app, id), (4, 4));
}

#[test]
fn a_password_field_double_click_selects_all() {
    let mut p = page();
    let (app, id) = (&mut p.app, p.password);
    let world = at(app, id, 8);
    click(app, world);
    click(app, world);
    assert_eq!(
        selection(app, id),
        (0, WORDS.len()),
        "its words do not show"
    );
}

#[test]
fn a_drag_held_past_an_input_edge_scrolls_it_with_the_pointer_still() {
    let mut p = page();
    let (app, id) = (&mut p.app, p.narrow);
    let press = at(app, id, 1);
    let scroll = |app: &RinchApp| {
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .get(id)
            .unwrap()
            .input_scroll_x
            .get()
    };
    down(app, press);
    // 20px right of the field's 120px box.
    let outside = (140.0, press.1);
    move_to(app, outside);
    let (anchor, first) = selection(app, id);
    assert_eq!(anchor, 1);
    assert!(
        first > 1 && first < LONG.len(),
        "the move selects to the edge: {first}"
    );
    let (mut head, mut scrolled) = (first, scroll(app));
    let mut frames = 0;
    while head < LONG.len() {
        ev(app, PlatformEvent::AboutToWait);
        let (a, h) = selection(app, id);
        assert_eq!(a, 1);
        assert!(h > head, "frame {frames}: the head moves on, {head} -> {h}");
        assert!(scroll(app) > scrolled, "frame {frames}: the field scrolls");
        (head, scrolled) = (h, scroll(app));
        frames += 1;
        assert!(frames < 100, "the drag reaches the end");
    }
    assert!(frames > 1, "it took several frames: {frames}");
    // At the end there is nothing more to scroll to: the clock stops.
    assert!(!app.tick_field_select_auto_scroll());
    up(app, outside);
    assert_eq!(selection(app, id), (1, LONG.len()));

    // Back to the left edge: it scrolls back to the start.
    fresh(app);
    let press = at(app, id, LONG.len() - 1);
    down(app, press);
    move_to(app, (-20.0, press.1));
    for _ in 0..100 {
        ev(app, PlatformEvent::AboutToWait);
    }
    assert_eq!(selection(app, id), (LONG.len() - 1, 0));
    assert_eq!(scroll(app), 0.0);
    up(app, (-20.0, press.1));
}

#[test]
fn a_drag_held_below_a_textarea_scrolls_it_down() {
    let mut p = page();
    let (app, id) = (&mut p.app, p.short);
    let scroll_top = |app: &RinchApp| {
        app.doc
            .as_ref()
            .unwrap()
            .borrow()
            .tree
            .get(id)
            .unwrap()
            .scroll_offset
            .1
    };
    let press = at(app, id, 1);
    down(app, press);
    let below = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (_, y, _, h) = super::hit_testing::painted_element_box(&d.tree, id);
        (press.0, y + h + 15.0)
    };
    move_to(app, below);
    let (_, first) = selection(app, id);
    assert!(first > 1, "the move selects into the text below: {first}");
    for _ in 0..100 {
        ev(app, PlatformEvent::AboutToWait);
    }
    up(app, below);
    let (anchor, head) = selection(app, id);
    assert_eq!(anchor, 1);
    assert_eq!(
        MANY_LINES[..head].matches('\n').count(),
        9,
        "the last line: {head}"
    );
    assert!(scroll_top(app) > 0.0, "the field scrolled down");
}

/// An edit under the held button ends the drag: the gesture's offsets index
/// the text it was made on, and the edit's selection is what stays (review
/// of #3255: a drag after typing two-byte chars over a word put the anchor
/// inside a char).
#[test]
fn an_edit_while_the_button_is_held_ends_the_drag() {
    let mut p = page();
    let (app, id) = (&mut p.app, p.input);
    let world = at(app, id, 8);
    click(app, world);
    down(app, world);
    assert_eq!(selection(app, id), (6, 11), "\"world\"");
    // Eight two-byte chars over "world": byte 11 is now inside one.
    ev(
        app,
        PlatformEvent::KeyDown {
            key: KeyCode::Other,
            logical_key: None,
            text: Some("éééééééé".into()),
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Fresh,
        },
    );
    assert_eq!(selection(app, id), (22, 22), "the typed text's caret");
    let q = at(app, id, 1);
    move_to(app, q);
    assert!(!app.field_select_held(), "the edit ended the drag");
    ev(app, PlatformEvent::AboutToWait);
    up(app, q);
    assert_eq!(
        selection(app, id),
        (22, 22),
        "the drag moves nothing after it"
    );
}
