//! What choosing a row does to the word, the field and the dictionary.

use super::*;

/// Choosing a suggestion in an `<input>` and in a `<textarea>` replaces the
/// word as typing would: `oninput` once with the new value, the caret after
/// the replacement, the word's mark gone at once and not put back by the
/// re-check, and one undo bringing the word back.
#[test]
fn a_suggestion_replaces_the_word_in_a_field_as_one_undoable_edit() {
    for tag in ["input", "textarea"] {
        configure(default_config());
        let mut p = page(&[(tag, "the helo wrld")], None);
        let id = p.fields[0];
        activate(&mut p.app, id);
        let at = field_point(&mut p.app, id, 5, 7);
        press(&mut p.app, at, MouseButton::Right);
        p.log.borrow_mut().clear();

        let row = row_point(&p.app, TextEditAction::Suggestion(0));
        press(&mut p.app, row, MouseButton::Left);
        assert!(!p.app.is_text_context_menu_open(), "{tag}");
        assert_eq!(field(&p.app), ("the hello wrld".into(), 9, 9), "{tag}");
        assert_eq!(*p.log.borrow(), ["0:the hello wrld"], "{tag}: oninput once");
        assert_eq!(field_marks(&mut p.app, id), ["wrld"], "{tag}: at once");
        p.app.spell_tick();
        assert_eq!(
            field_marks(&mut p.app, id),
            ["wrld"],
            "{tag}: not re-marked"
        );
        assert_eq!(p.app.text_edit_state().unwrap().spelling, None, "{tag}");

        undo(&mut p.app);
        assert_eq!(field(&p.app).0, "the helo wrld", "{tag}: one undo");
        assert_eq!(
            p.log.borrow().last().map(String::as_str),
            Some("0:the helo wrld"),
            "{tag}"
        );
        p.app.spell_tick();
        assert_eq!(field_marks(&mut p.app, id), ["helo", "wrld"], "{tag}");
    }
}

/// The same in the editor: the word selected by the press, the suggestion
/// in its place through the typing path (`on_change` once), the caret after
/// it, the mark gone, and one undo bringing the word back, selected (the
/// history restores the selection the edit started from, as Chrome does).
#[test]
fn a_suggestion_replaces_the_word_in_the_editor_as_one_undoable_edit() {
    configure(default_config());
    let mut p = page(&[], Some("<p>the helo wrld</p>"));
    let h = p.editor.clone().unwrap();
    let at = editor_point(&p.app, &h, 13, 14);
    press(&mut p.app, at, MouseButton::Left);
    assert_eq!(editor_marks(&h), ["helo", "wrld"]);

    // "the helo wrld": the paragraph opens at 0, "helo" is 5..9.
    let at = editor_point(&p.app, &h, 6, 8);
    press(&mut p.app, at, MouseButton::Right);
    let sel = h.selection();
    assert_eq!(
        (sel.from(), sel.to()),
        (Pos(5), Pos(9)),
        "the word is selected"
    );
    assert_eq!(
        rows(&p.app)[..3],
        [
            (TextEditAction::Suggestion(0), true),
            (TextEditAction::Suggestion(1), true),
            (TextEditAction::AddToDictionary, true)
        ]
    );
    assert_eq!(
        panel_lines(&p.app)[..5],
        ["hello", "house", "--", "Add to dictionary", "--"]
    );
    p.log.borrow_mut().clear();

    let row = row_point(&p.app, TextEditAction::Suggestion(0));
    press(&mut p.app, row, MouseButton::Left);
    assert_eq!(editor_text(&h), "the hello wrld");
    let sel = h.selection();
    assert_eq!(
        (sel.from(), sel.to()),
        (Pos(10), Pos(10)),
        "the caret after it"
    );
    assert_eq!(*p.log.borrow(), ["editor"], "on_change once");
    assert_eq!(editor_marks(&h), ["wrld"]);

    undo(&mut p.app);
    assert_eq!(editor_text(&h), "the helo wrld", "one undo");
    let sel = h.selection();
    assert_eq!((sel.from(), sel.to()), (Pos(5), Pos(9)));
}

/// "Add to dictionary" puts the word in the app's personal dictionary (its
/// listener hears it, so the app can save it) and every mark of it goes at
/// once: in the field pressed, in another field, and in the editor, while
/// the other words stay marked and the selection stays.
#[test]
fn add_to_dictionary_clears_the_word_everywhere_and_tells_the_app() {
    let personal = Arc::new(PersonalDictionary::new());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let heard_in = heard.clone();
    personal.add_listener(move |c| heard_in.lock().unwrap().push(format!("{c:?}")));
    configure(
        SpellcheckConfig::new().checker(checker().with_personal_dictionary(personal.clone())),
    );
    let mut p = page(
        &[("textarea", "the helo wrld"), ("input", "a helo")],
        Some("<p>helo cta</p>"),
    );
    let (a, b) = (p.fields[0], p.fields[1]);
    let h = p.editor.clone().unwrap();
    let at = editor_point(&p.app, &h, 7, 8);
    press(&mut p.app, at, MouseButton::Left);
    activate(&mut p.app, b);
    activate(&mut p.app, a);
    assert_eq!(field_marks(&mut p.app, a), ["helo", "wrld"]);
    assert_eq!(field_marks(&mut p.app, b), ["helo"]);
    assert_eq!(editor_marks(&h), ["helo", "cta"]);

    let at = field_point(&mut p.app, a, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    // The press alone, with no inbox turn after it: the marks go in the same
    // event, not on a later turn.
    let (x, y) = row_point(&p.app, TextEditAction::AddToDictionary);
    let button = MouseButton::Left;
    p.app
        .handle_event(PlatformEvent::MouseDown { x, y, button }, VP, 1.0);
    assert!(!p.app.is_text_context_menu_open());

    assert_eq!(*heard.lock().unwrap(), [r#"Added("helo")"#]);
    assert_eq!(personal.words(), ["helo"]);
    let d = p.app.doc.as_ref().unwrap().borrow();
    let marks = |id| {
        d.spelling_marks(id)
            .map(|m| {
                m.ranges
                    .iter()
                    .map(|r| m.text[r.clone()].to_string())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    assert_eq!(
        marks(a),
        ["wrld"],
        "the field pressed, before any inbox turn"
    );
    assert_eq!(marks(b), Vec::<String>::new(), "another field");
    drop(d);
    assert_eq!(editor_marks(&h), ["cta"], "the editor");
    assert_eq!(
        field(&p.app),
        ("the helo wrld".into(), 4, 8),
        "the selection stays"
    );
    assert!(p.log.borrow().is_empty(), "no input event");
}

/// The menu row and the seam run the same thing: a shell presentation gets
/// the spelling in `text_edit_state` and `perform_text_edit(Suggestion(0))`
/// leaves the field, its events and its history exactly as the DOM row did.
#[test]
fn the_menu_row_and_the_seam_agree() {
    let run = |shell: bool| {
        configure(default_config());
        let mut p = page(&[("input", "the helo wrld")], None);
        let id = p.fields[0];
        activate(&mut p.app, id);
        if shell {
            p.app
                .set_text_context_menu_presentation(TextContextMenuPresentation::Shell);
        }
        let at = field_point(&mut p.app, id, 5, 7);
        let actions = press(&mut p.app, at, MouseButton::Right);
        assert_eq!(actions.contains(&AppAction::ShowTextContextMenu), shell);
        let state = p.app.text_edit_state().unwrap();
        let s = state.spelling.unwrap();
        assert_eq!(s.word, "helo");
        assert_eq!(s.suggestions, ["hello", "house"]);
        p.log.borrow_mut().clear();
        if shell {
            p.app.perform_text_edit(TextEditAction::Suggestion(0));
        } else {
            let row = row_point(&p.app, TextEditAction::Suggestion(0));
            press(&mut p.app, row, MouseButton::Left);
        }
        let after = (
            field(&p.app),
            p.log.borrow().clone(),
            field_marks(&mut p.app, id),
        );
        undo(&mut p.app);
        (after, field(&p.app).0)
    };
    let by_row = run(false);
    assert_eq!(by_row.0.0, ("the hello wrld".into(), 9, 9));
    assert_eq!(run(true), by_row);

    // And the seam does nothing once the word is no longer the selection.
    configure(default_config());
    let mut p = page(&[("input", "the helo wrld")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    p.app
        .set_text_context_menu_presentation(TextContextMenuPresentation::Shell);
    let at = field_point(&mut p.app, id, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    p.app.focused_input_state.as_mut().unwrap().selection = rinch_editable::Selection::cursor(1);
    assert_eq!(p.app.text_edit_state().unwrap().spelling, None);
    assert!(
        p.app
            .perform_text_edit(TextEditAction::Suggestion(0))
            .is_empty()
    );
    assert!(
        p.app
            .perform_text_edit(TextEditAction::AddToDictionary)
            .is_empty()
    );
    assert_eq!(field(&p.app).0, "the helo wrld");
}

/// The value changes under the open menu: choosing a suggestion then does
/// nothing, whether the app rewrote the value elsewhere (the marks were made
/// for the old text) or an edit put a different misspelled word where the
/// selection is.
#[test]
fn a_suggestion_does_nothing_once_the_value_changed() {
    // The app writes the value: the word is still at the selection, but the
    // marks were made for the old text.
    configure(default_config());
    let mut p = page(&[("input", "the helo wrld")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    let at = field_point(&mut p.app, id, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    assert!(p.app.text_edit_state().unwrap().spelling.is_some());
    p.app
        .doc
        .as_ref()
        .unwrap()
        .borrow_mut()
        .set_attribute(NodeId(id), "value", "the helo world");
    assert_eq!(p.app.text_edit_state().unwrap().spelling, None);
    assert_eq!(field(&p.app), ("the helo world".into(), 4, 8));
    p.log.borrow_mut().clear();
    assert!(
        p.app
            .perform_text_edit(TextEditAction::Suggestion(0))
            .is_empty()
    );
    assert_eq!(field(&p.app).0, "the helo world");
    assert!(p.log.borrow().is_empty());

    // An edit makes the word another misspelled word, marked at the same
    // place, and the selection is put back over it.
    configure(default_config());
    let mut p = page(&[("input", "the helo wrld")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    let at = field_point(&mut p.app, id, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    key_with(&mut p.app, KeyCode::Escape, Modifiers::default());
    p.app.focused_input_state.as_mut().unwrap().selection = rinch_editable::Selection::new(5, 6);
    p.app
        .handle_input_edit_command(rinch_editable::EditCommand::InsertText("x".into()));
    p.app.spell_tick();
    assert_eq!(field_marks(&mut p.app, id), ["hxlo", "wrld"]);
    p.app.focused_input_state.as_mut().unwrap().selection = rinch_editable::Selection::new(4, 8);
    assert_eq!(p.app.text_edit_state().unwrap().spelling, None);
    p.log.borrow_mut().clear();
    assert!(
        p.app
            .perform_text_edit(TextEditAction::Suggestion(0))
            .is_empty()
    );
    assert_eq!(field(&p.app).0, "the hxlo wrld");
    assert!(p.log.borrow().is_empty());
}

/// The keyboard walks the spelling rows like the edit rows: Down from
/// nothing to the first suggestion, on through "Add to dictionary" into the
/// edit rows, Up wrapping back; Enter runs the highlighted suggestion. A
/// disabled "No spelling suggestions" row is passed over.
#[test]
fn the_keyboard_walks_the_spelling_rows() {
    configure(default_config());
    let mut p = page(&[("textarea", "the helo wrld")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    let at = field_point(&mut p.app, id, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    let down = |p: &mut Page| key_with(&mut p.app, KeyCode::ArrowDown, Modifiers::default());
    down(&mut p);
    assert_eq!(highlighted(&p.app), Some(TextEditAction::Suggestion(0)));
    down(&mut p);
    assert_eq!(highlighted(&p.app), Some(TextEditAction::Suggestion(1)));
    down(&mut p);
    assert_eq!(highlighted(&p.app), Some(TextEditAction::AddToDictionary));
    down(&mut p);
    let first_edit = if cfg!(feature = "clipboard") {
        TextEditAction::Cut
    } else {
        TextEditAction::SelectAll
    };
    assert_eq!(highlighted(&p.app), Some(first_edit));
    key_with(&mut p.app, KeyCode::Home, Modifiers::default());
    key_with(&mut p.app, KeyCode::ArrowUp, Modifiers::default());
    assert_eq!(
        highlighted(&p.app),
        Some(TextEditAction::SelectAll),
        "wraps"
    );
    key_with(&mut p.app, KeyCode::ArrowDown, Modifiers::default());
    key_with(&mut p.app, KeyCode::ArrowDown, Modifiers::default());
    assert_eq!(highlighted(&p.app), Some(TextEditAction::Suggestion(1)));
    key_with(&mut p.app, KeyCode::Enter, Modifiers::default());
    assert!(!p.app.is_text_context_menu_open());
    assert_eq!(field(&p.app), ("the house wrld".into(), 9, 9));

    // The disabled stand-in row is never highlighted.
    configure(default_config().menu_no_suggestions_row(true));
    let mut p = page(&[("input", "the qwzx is")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    let at = field_point(&mut p.app, id, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    assert_eq!(panel_lines(&p.app)[0], "[No spelling suggestions]");
    down(&mut p);
    assert_eq!(highlighted(&p.app), Some(TextEditAction::AddToDictionary));
    key_with(&mut p.app, KeyCode::End, Modifiers::default());
    key_with(&mut p.app, KeyCode::ArrowDown, Modifiers::default());
    assert_eq!(
        highlighted(&p.app),
        Some(TextEditAction::AddToDictionary),
        "wraps past it"
    );
}
