//! Text selected with a finger: what a tap on it means, its handles, and the
//! caret moved from the space bar (`app/touch_selection.rs`).

use super::*;
use rinch_editor_core::{Pos, Selection};

const VP: (u32, u32) = (400, 300);
const TEXT: &str = "one two naïve 👍🏽 four five six seven eight nine ten eleven\nlast words";

fn mounted(make: impl Fn(&mut RenderScope) -> NodeHandle + 'static) -> RinchApp {
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_attribute("style", "width: 400px; height: 300px");
        root.append_child(&make(scope));
        root
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    app
}

/// A page with one `tag` holding `value`, which has the focus: 200 wide, so
/// that [`TEXT`] wraps, and `height` high.
fn field(tag: &'static str, kind: &'static str, value: &'static str, height: u32) -> RinchApp {
    let id: Rc<std::cell::Cell<u64>> = Rc::default();
    let out = id.clone();
    let mut app = mounted(move |scope| {
        let field = scope.create_element(tag);
        field.set_attribute("type", kind);
        field.set_attribute("value", value);
        field.set_attribute(
            "style",
            &format!(
                "display: block; box-sizing: border-box; width: 200px; height: {height}px; \
                 padding: 4px; font-size: 16px; line-height: 20px"
            ),
        );
        out.set(field.node_id().0);
        field
    });
    app.focus_from_press(id.get());
    app
}

fn editor(html: &str) -> (RinchApp, crate::editor::EditorHandle) {
    let handle = crate::editor::create_editor();
    assert!(handle.load_html(html));
    let mounted_handle = handle.clone();
    let mut app = mounted(move |scope| {
        let root = mounted_handle.mount(scope);
        root.set_attribute(
            "style",
            "width: 300px; height: 200px; font-size: 16px; line-height: 20px",
        );
        root
    });
    app.set_focus_target(FocusTarget::Editor(handle.container_id()));
    (app, handle)
}

fn tap(app: &mut RinchApp, (x, y): (f32, f32)) -> bool {
    let tap = app.before_text_tap(x, y);
    for down in [true, false] {
        let button = MouseButton::Left;
        let event = if down {
            PlatformEvent::MouseDown { x, y, button }
        } else {
            PlatformEvent::MouseUp { x, y, button }
        };
        app.handle_event(event, VP, 1.0);
    }
    tap.is_some_and(|tap| app.after_text_tap(tap))
}

/// Not the second of a run, whenever it comes.
fn lone_tap(app: &mut RinchApp, at: (f32, f32)) -> bool {
    app.click_count = 0;
    tap(app, at)
}

/// Select `text`, which the field's holds once.
fn select(app: &mut RinchApp, text: &str) {
    let all = app.typing_state().unwrap().text;
    let at = all.find(text).unwrap();
    let units = |upto: usize| all[..upto].encode_utf16().count();
    app.select_for_typing(units(at)..units(at + text.len()));
}

fn selected(app: &RinchApp) -> String {
    let now = app.typing_state().unwrap();
    now.text[now.selection].into()
}

fn ends(app: &mut RinchApp) -> [(f32, f32); 2] {
    let ends = app.selection_ends().unwrap();
    [ends.start, ends.end].map(|end| {
        let (x, y, _, h) = end.unwrap();
        (x, y + h / 2.0)
    })
}

/// The middle of `text` where it is drawn.
fn middle_of(app: &mut RinchApp, text: &str) -> (f32, f32) {
    let was = app.typing_state().unwrap().selection;
    select(app, text);
    let [(x0, y), (x1, _)] = ends(app);
    let all = app.typing_state().unwrap().text;
    let units = |upto: usize| all[..upto].encode_utf16().count();
    app.select_for_typing(units(was.start)..units(was.end));
    ((x0 + x1) / 2.0, y)
}

#[test]
fn a_tap_on_the_selection_keeps_it_and_asks_for_the_menu() {
    let mut app = field("textarea", "", TEXT, 200);
    let inside = middle_of(&mut app, "two");
    let outside = middle_of(&mut app, "four");
    select(&mut app, "one two");
    assert!(lone_tap(&mut app, inside));
    assert_eq!(selected(&app), "one two");
    assert!(!lone_tap(&mut app, outside));
    assert_eq!(selected(&app), "");
}

/// The blank after the last letter is the end of the text too, and there is
/// nowhere else to be rid of a selection of everything.
#[test]
fn a_tap_past_the_end_of_it_all_drops_the_selection() {
    let mut app = field("input", "text", "one two", 28);
    select(&mut app, "one two");
    assert!(app.field_is_all_selected());
    let [_, (x, y)] = ends(&mut app);
    assert!(lone_tap(&mut app, (x - 2.0, y)));
    assert_eq!(selected(&app), "one two");
    assert!(!lone_tap(&mut app, (x + 40.0, y)));
    assert_eq!(selected(&app), "");
    assert!(!app.field_is_all_selected());
}

#[test]
fn a_tap_where_the_caret_is_asks_for_the_menu() {
    let mut app = field("textarea", "", TEXT, 200);
    let (one, four) = (middle_of(&mut app, "two"), middle_of(&mut app, "four"));
    assert!(!lone_tap(&mut app, one), "the caret came here");
    assert!(lone_tap(&mut app, one));
    assert!(!lone_tap(&mut app, four));
}

#[test]
fn a_tap_that_brings_the_focus_asks_for_nothing() {
    let mut app = field("textarea", "", TEXT, 200);
    let at = middle_of(&mut app, "two");
    app.set_focus_target(FocusTarget::None);
    assert!(!lone_tap(&mut app, at));
    assert!(app.typing_state().is_some());
}

#[test]
fn two_taps_select_a_word_and_three_a_paragraph() {
    let mut app = field("textarea", "", TEXT, 200);
    let at = middle_of(&mut app, "naïve");
    lone_tap(&mut app, at);
    assert!(tap(&mut app, at));
    assert_eq!(selected(&app), "naïve");
    assert!(tap(&mut app, at));
    assert!(selected(&app).starts_with("one two"));
}

#[test]
fn a_long_press_selects_the_word_or_all_of_a_password() {
    for (kind, value, at, word) in [
        ("text", "one naïve two", 6, "naïve"),
        ("text", "one 👍🏽 two", 4, "👍🏽"),
        ("text", "", 0, ""),
    ] {
        let mut app = field("input", kind, value, 28);
        app.select_for_typing(at..at);
        app.select_word_for_touch();
        assert_eq!(selected(&app), word);
    }
    let mut app = field("input", "password", "one two", 28);
    app.select_for_typing(1..1);
    app.select_word_for_touch();
    assert_eq!(selected(&app).chars().count(), 7);
}

#[test]
fn a_long_press_on_a_selection_leaves_it() {
    let mut app = field("input", "text", "one two three", 28);
    select(&mut app, "two three");
    app.select_word_for_touch();
    assert_eq!(selected(&app), "two three");
}

#[test]
fn a_handle_moves_its_end_and_may_pass_the_other() {
    let mut app = field("textarea", "", TEXT, 200);
    let (last, two) = (middle_of(&mut app, "last"), middle_of(&mut app, "two"));
    select(&mut app, "four");
    let [_, end] = ends(&mut app);
    app.begin_handle_drag(false, end.0, end.1);
    // Over a wrapped line and a line break.
    app.drag_handle_to(last.0, last.1, VP, 1.0);
    assert!(selected(&app).starts_with("four five"));
    assert!(selected(&app).contains('\n'));
    app.drag_handle_to(two.0, two.1, VP, 1.0);
    assert!(selected(&app).ends_with("👍🏽 "), "{}", selected(&app));
    app.end_handle_drag();
    // A later move is a pointer's, and selects nothing.
    let was = selected(&app);
    let (x, y) = last;
    app.handle_event(PlatformEvent::MouseMove { x, y }, VP, 1.0);
    assert_eq!(selected(&app), was);
}

#[test]
fn a_handle_never_closes_the_selection() {
    let mut app = field("input", "text", "one two three", 28);
    select(&mut app, "two");
    let [start, end] = ends(&mut app);
    app.begin_handle_drag(true, start.0, start.1);
    app.drag_handle_to(end.0, end.1, VP, 1.0);
    assert_ne!(selected(&app), "");
    app.end_handle_drag();
}

#[test]
fn an_end_scrolled_out_of_sight_has_no_handle() {
    let mut app = field("textarea", "", TEXT, 48);
    app.handle_select_all(false);
    app.resolve_and_repaint(400.0, 300.0);
    let ends = app.selection_ends().unwrap();
    assert!(
        ends.start.is_none() != ends.end.is_none(),
        "one of them: {ends:?}"
    );
}

#[test]
fn a_caret_or_a_composition_has_no_handles() {
    let mut app = field("input", "text", "one two", 28);
    app.select_for_typing(1..1);
    assert!(app.selection_ends().is_none());
    assert!(app.field_composition().is_none());
    select(&mut app, "two");
    let text = "に".to_string();
    let preedit = ImeEvent::Preedit { text, cursor: None };
    app.handle_event(PlatformEvent::Ime(preedit), VP, 1.0);
    assert!(app.selection_ends().is_none());
    assert_eq!(app.field_composition().as_deref(), Some("に"));
}

/// Steps too small to reach the next letter add up to what one long one does.
#[test]
fn the_space_bar_carries_the_caret_as_far_as_the_finger() {
    let caret = |app: &RinchApp| app.typing_state().unwrap().selection.start;
    let mut app = field("textarea", "", TEXT, 200);
    app.select_for_typing(0..0);
    let left = app.move_caret_by((60.0, 0.0));
    let at = caret(&app);
    assert!(at > 3 && left.0.abs() < 10.0);

    app.select_for_typing(0..0);
    let mut ahead = (0.0, 0.0);
    for _ in 0..60 {
        ahead = app.move_caret_by((ahead.0 + 1.0, ahead.1));
    }
    assert_eq!(caret(&app), at);

    // A line down of the wrapped text, and no further than its last.
    app.move_caret_by((0.0, 20.0));
    let below = caret(&app);
    assert!(below > at && !app.typing_state().unwrap().text[..below].contains('\n'));
    for _ in 0..30 {
        app.move_caret_by((0.0, 20.0));
    }
    assert!(app.typing_state().unwrap().text[..caret(&app)].contains('\n'));
}

#[cfg(feature = "clipboard")]
#[test]
fn what_the_system_hands_over_is_pasted_over_the_selection() {
    let mut app = field("input", "text", "one two", 28);
    select(&mut app, "two");
    app.paste_given(Some("2".into()), Some("<b>2</b>".into()));
    assert_eq!(app.focused_input_value, "one 2");
    app.paste_given(None, None);
    assert_eq!(app.focused_input_value, "one 2");

    let (mut app, handle) = editor("<p>one two</p>");
    handle.set_selection(Selection::text(Pos(5), Pos(8)));
    app.paste_given(Some("2".into()), Some("<b>2</b>".into()));
    assert_eq!(app.typing_state().unwrap().text, "one 2");
    let doc = format!("{:?}", handle.doc());
    assert!(doc.contains("bold") || doc.contains("strong"), "{doc}");
}

#[test]
fn an_editors_selection_has_the_same() {
    let (mut app, handle) = editor("<p>one two</p><p>three four</p>");
    handle.set_selection(Selection::cursor(Pos(2)));
    app.select_word_for_touch();
    assert_eq!(handle.selection(), Selection::text(Pos(1), Pos(4)));
    app.refresh_editor_overlays();
    app.resolve_and_repaint(400.0, 300.0);
    let [start, end] = ends(&mut app);

    let on_it = ((start.0 + end.0) / 2.0, start.1);
    assert!(lone_tap(&mut app, on_it));
    assert_eq!(handle.selection(), Selection::text(Pos(1), Pos(4)));

    // The handle at the end into the second paragraph, then before the start.
    app.begin_handle_drag(false, end.0, end.1);
    let below = handle.caret_rect(Pos(13)).unwrap();
    app.drag_handle_to(below.x, below.y + below.height / 2.0, VP, 1.0);
    assert_eq!(handle.selection().from(), Pos(1));
    assert_eq!(handle.selection().to(), Pos(13));
    app.drag_handle_to(start.0, start.1, VP, 1.0);
    assert!(!handle.selection().is_empty());
    app.end_handle_drag();

    handle.set_selection(Selection::cursor(Pos(1)));
    app.move_caret_by((0.0, below.y - start.1 + below.height / 2.0));
    assert_eq!(handle.selection().head(), Pos(10));
}
