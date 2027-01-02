//! What an on-screen keyboard is told of the focused field, and its selection
//! (`app/typing.rs`).

use super::super::typing::{Capitals, EnterKey, Keys, TypingState, TypingTraits};
use super::*;
use rinch_editor_core::{Pos, Selection};

/// A page with one `tag` holding `value`, which has the focus.
fn field(tag: &'static str, attrs: &'static [(&'static str, &'static str)]) -> RinchApp {
    let id: Rc<std::cell::Cell<u64>> = Rc::default();
    let out = id.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let field = scope.create_element(tag);
        for (name, value) in attrs {
            field.set_attribute(name, value);
        }
        out.set(field.node_id().0);
        field
    });
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    app.focus_from_press(id.get());
    app
}

fn traits(attrs: &'static [(&'static str, &'static str)]) -> TypingTraits {
    TypingTraits::of(
        |name| attrs.iter().find(|(n, _)| *n == name).map(|(_, v)| *v),
        true,
        false,
    )
}

fn now(app: &RinchApp) -> TypingState {
    app.typing_state().expect("a field that takes text")
}

#[test]
fn a_field_tells_its_text_and_takes_a_selection() {
    let mut app = field("input", &[("value", "a👍 cat")]);
    assert_eq!(now(&app).text, "a👍 cat");
    // In UTF-16: the emoji is two.
    app.select_for_typing(4..7);
    let state = now(&app);
    assert_eq!(&state.text[state.selection], "cat");
    app.handle_text_input("d");
    assert_eq!(now(&app).text, "a👍 d");
    app.select_for_typing(0..99);
    assert_eq!(now(&app).selection, 0..7);
}

#[test]
fn a_password_is_told_as_bullets_and_selected_by_character() {
    let mut app = field("input", &[("type", "password"), ("value", "pä👍s")]);
    let state = now(&app);
    assert!(state.traits.secure);
    assert_eq!(state.text, "\u{2022}".repeat(4));
    app.select_for_typing(1..3);
    assert_eq!(now(&app).selection, 3..9);
    app.handle_text_input("x");
    assert_eq!(app.focused_input_value, "pxs");
}

#[test]
fn a_composition_is_told_apart_from_the_text() {
    let mut app = field("textarea", &[("value", "x")]);
    let preedit = |text: &str| {
        PlatformEvent::Ime(ImeEvent::Preedit {
            text: text.into(),
            cursor: None,
        })
    };
    app.handle_event(preedit("に"), (400, 300), 1.0);
    let state = now(&app);
    assert!(state.composing);
    assert_eq!(state.text, "x");
}

#[test]
fn what_takes_no_text_has_no_keyboard() {
    assert!(field("input", &[("readonly", "")]).typing_state().is_none());
    assert!(
        field("input", &[("type", "checkbox")])
            .typing_state()
            .is_none()
    );
    assert!(field("div", &[]).typing_state().is_none());
}

/// Whatever takes the text focus: a type with no keyboard of its own, and a
/// control the app drives itself.
#[test]
fn every_text_focus_has_a_keyboard() {
    for (tag, attrs) in [
        ("input", &[("type", "date"), ("value", "2026")]),
        ("div", &[("data-oninput", "1"), ("value", "2026")]),
    ] {
        assert_eq!(now(&field(tag, attrs)).traits.keys, Keys::Text, "{tag}");
    }
}

#[test]
fn an_editor_tells_the_block_the_caret_is_in() {
    let handle = crate::editor::create_editor();
    assert!(handle.load_html("<p>one</p><p>t👍o<br><b>three</b></p>"));
    let mounted = handle.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| mounted.mount(scope));
    app.mount_component(400.0, 300.0);
    app.resolve_and_repaint(400.0, 300.0);
    app.set_focus_target(FocusTarget::Editor(handle.container_id()));
    // `<p>one</p>` is five positions, the second block's content starts at 6.
    handle.set_selection(Selection::cursor(Pos(8)));
    let state = now(&app);
    assert_eq!(state.text, "t👍o\nthree");
    assert_eq!(state.selection, 5..5);

    // After the break, which is a position like a letter.
    app.select_for_typing(5..10);
    assert_eq!(handle.selection(), Selection::text(Pos(10), Pos(15)));
    assert!(handle.insert_text("3"));
    assert_eq!(now(&app).text, "t👍o\n3");

    // From the block before: what of it is here.
    handle.set_selection(Selection::text(Pos(2), Pos(7)));
    assert_eq!(now(&app).selection, 0..1);
}

#[test]
fn the_keyboard_is_the_one_a_browser_shows() {
    let keys = |attrs| traits(attrs).keys;
    assert_eq!(keys(&[]), Keys::Text);
    assert_eq!(keys(&[("type", "email")]), Keys::Email);
    assert_eq!(keys(&[("type", "number")]), Keys::NumberInput);
    assert_eq!(keys(&[("type", "TEL")]), Keys::Phone);
    // `inputmode` has the last word.
    assert_eq!(
        keys(&[("type", "number"), ("inputmode", "decimal")]),
        Keys::Decimal
    );
    assert_eq!(keys(&[("type", "url"), ("inputmode", "text")]), Keys::Text);
}

#[test]
fn return_says_what_it_does() {
    let enter = |attrs| traits(attrs).enter;
    assert_eq!(enter(&[]), EnterKey::Return);
    assert_eq!(enter(&[("type", "search")]), EnterKey::Search);
    assert_eq!(
        enter(&[("type", "search"), ("enterkeyhint", "done")]),
        EnterKey::Done
    );
    let submits = |is_input| TypingTraits::of(|_| None, is_input, true).enter;
    assert_eq!(submits(true), EnterKey::Go);
    // Shift+Enter aside, a text area's Return is a line break to look at.
    assert_eq!(submits(false), EnterKey::Return);
}

#[test]
fn capitals_and_corrections_are_for_prose() {
    let plain = traits(&[]);
    assert_eq!(plain.capitals, Capitals::Sentences);
    assert!(plain.autocorrect && plain.spellcheck && !plain.secure);
    for ty in ["email", "url", "password"] {
        let attrs = [("type", ty), ("autocapitalize", "words")];
        let t = TypingTraits::of(
            |name| attrs.iter().find(|(n, _)| *n == name).map(|(_, v)| *v),
            true,
            false,
        );
        assert_eq!(t.capitals, Capitals::None, "{ty}");
        assert!(!t.autocorrect && !t.spellcheck, "{ty}");
    }
    let asked = traits(&[
        ("autocapitalize", "characters"),
        ("autocorrect", "off"),
        ("spellcheck", "false"),
    ]);
    assert_eq!(asked.capitals, Capitals::Characters);
    assert!(!asked.autocorrect && !asked.spellcheck);
}
