//! Which rows the menu shows for the word pressed.

use super::*;

/// A right press on a marked word in a `<textarea>` selects the word, as
/// Chrome does, and the menu shows its suggestions (the engine's, at most
/// three), a separator, "Add to dictionary", a separator, then the edit
/// rows. The state a shell reads says the same.
#[test]
fn a_marked_word_opens_its_suggestions_above_the_edit_rows() {
    configure(default_config());
    let mut p = page(&[("textarea", "the helo wrld")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    assert_eq!(field_marks(&mut p.app, id), ["helo", "wrld"]);

    let at = field_point(&mut p.app, id, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    assert_eq!(
        field(&p.app),
        ("the helo wrld".into(), 4, 8),
        "the word is selected"
    );

    let expected = checker().suggest("helo", 3);
    assert_eq!(expected, ["hello", "house"], "the fixture's suggestions");
    let mut want: Vec<(TextEditAction, bool)> = vec![
        (TextEditAction::Suggestion(0), true),
        (TextEditAction::Suggestion(1), true),
        (TextEditAction::AddToDictionary, true),
    ];
    let clip = cfg!(feature = "clipboard");
    want.extend([(TextEditAction::Cut, clip), (TextEditAction::Copy, clip)]);
    want.extend([
        (TextEditAction::Paste, clip),
        (TextEditAction::SelectAll, true),
    ]);
    assert_eq!(rows(&p.app), want);
    let mut lines: Vec<String> = vec!["hello".into(), "house".into(), "--".into()];
    lines.push("Add to dictionary".into());
    lines.push("--".into());
    lines.extend(edit_lines());
    assert_eq!(panel_lines(&p.app), lines);

    let s = p.app.text_edit_state().unwrap().spelling.unwrap();
    assert_eq!(s.word, "helo");
    assert_eq!(s.suggestions, ["hello", "house"]);
    assert!(s.can_add_to_dictionary && !s.suggestions_pending && !s.show_no_suggestions);
}

/// A checker with five suggestions for every misspelled word, recording the
/// most it was asked for.
struct Many(HunspellChecker, Arc<Mutex<Vec<usize>>>);

impl SpellChecker for Many {
    fn check(&self, word: &str) -> bool {
        self.0.check(word)
    }
    fn suggest(&self, _: &str, max: usize) -> Vec<String> {
        self.1.lock().unwrap().push(max);
        ["one", "two", "three", "four", "five"]
            .iter()
            .take(max)
            .map(|s| s.to_string())
            .collect()
    }
    fn add_to_dictionary(&self, word: &str) {
        self.0.add_to_dictionary(word)
    }
    fn ignore(&self, word: &str) {
        self.0.ignore(word)
    }
    fn languages(&self) -> Vec<String> {
        self.0.languages()
    }
}

/// The menu shows the engine's suggestions up to the configured number
/// (default three, Chrome's), best first, and asks the engine for no more;
/// `0` asks for none.
#[test]
fn the_suggestion_count_is_configurable() {
    for (count, asked) in [(None, vec![3]), (Some(1), vec![1]), (Some(0), vec![])] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut config = SpellcheckConfig::new().checker(Many(checker(), seen.clone()));
        if let Some(n) = count {
            config = config.menu_suggestions(n);
        }
        configure(config);
        let mut p = page(&[("input", "a wrold")], None);
        let id = p.fields[0];
        activate(&mut p.app, id);
        let at = field_point(&mut p.app, id, 3, 5);
        press(&mut p.app, at, MouseButton::Right);
        let n = asked.first().copied().unwrap_or(0);
        let got: Vec<TextEditAction> = rows(&p.app)
            .into_iter()
            .map(|(a, _)| a)
            .filter(|a| matches!(a, TextEditAction::Suggestion(_)))
            .collect();
        let expect: Vec<TextEditAction> = (0..n).map(TextEditAction::Suggestion).collect();
        assert_eq!(got, expect, "menu_suggestions({count:?})");
        assert_eq!(&panel_lines(&p.app)[..n], &["one", "two", "three"][..n]);
        assert_eq!(*seen.lock().unwrap(), asked, "{count:?}");
    }
}

/// A word with no suggestion shows no row for it (Chrome 158 shows none,
/// only "Add to dictionary"); the app can ask for Chrome's disabled "No
/// spelling suggestions" row, and can take "Add to dictionary" away.
#[test]
fn no_suggestions_shows_add_to_dictionary_or_the_optional_row() {
    assert!(checker().suggest("qwzx", 3).is_empty());
    for (no_row, add, spell_lines) in [
        (false, true, vec!["Add to dictionary", "--"]),
        (
            true,
            true,
            vec!["[No spelling suggestions]", "--", "Add to dictionary", "--"],
        ),
        (true, false, vec!["[No spelling suggestions]", "--"]),
        (false, false, vec![]),
    ] {
        configure(
            default_config()
                .menu_no_suggestions_row(no_row)
                .menu_add_to_dictionary(add),
        );
        let mut p = page(&[("input", "the qwzx is")], None);
        let id = p.fields[0];
        activate(&mut p.app, id);
        let at = field_point(&mut p.app, id, 5, 7);
        press(&mut p.app, at, MouseButton::Right);
        let mut want: Vec<String> = spell_lines.iter().map(|s| s.to_string()).collect();
        want.extend(edit_lines());
        assert_eq!(panel_lines(&p.app), want, "no_row {no_row}, add {add}");
        // The stand-in row is not an item: the keyboard and the pointer pass it.
        let mut items: Vec<TextEditAction> = Vec::new();
        if add {
            items.push(TextEditAction::AddToDictionary);
        }
        items.extend(EDIT_ROWS);
        assert_eq!(
            rows(&p.app).into_iter().map(|(a, _)| a).collect::<Vec<_>>(),
            items
        );
    }
}

/// A right press on a word that is not marked opens the plain menu, with the
/// caret at the press (no word selected); a press on a marked word inside a
/// wider selection keeps the selection and offers no spelling, as Chrome
/// does. Neither leaves spelling in the state.
#[test]
fn an_unmarked_word_or_a_wider_selection_gets_no_spelling() {
    configure(default_config());
    let mut p = page(&[("textarea", "the helo wrld")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    assert_eq!(field_marks(&mut p.app, id), ["helo", "wrld"]);

    let at = field_point(&mut p.app, id, 1, 2);
    press(&mut p.app, at, MouseButton::Right);
    let (_, start, end) = field(&p.app);
    assert_eq!(start, end, "a caret, no selection");
    assert!(start <= 3);
    assert_eq!(
        rows(&p.app).iter().map(|r| r.0).collect::<Vec<_>>(),
        EDIT_ROWS
    );
    assert_eq!(panel_lines(&p.app), edit_lines_for(false));
    assert_eq!(p.app.text_edit_state().unwrap().spelling, None);
    key_with(&mut p.app, KeyCode::Escape, Modifiers::default());

    p.app.focused_input_state.as_mut().unwrap().selection = rinch_editable::Selection::new(2, 11);
    let at = field_point(&mut p.app, id, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    assert_eq!(field(&p.app), ("the helo wrld".into(), 2, 11), "kept");
    assert_eq!(
        rows(&p.app).iter().map(|r| r.0).collect::<Vec<_>>(),
        EDIT_ROWS
    );
    assert_eq!(p.app.text_edit_state().unwrap().spelling, None);
}

/// Nothing new runs for a right press when no word is marked: the spelling
/// rows are never built, so a menu on a page with no marks has the panel it
/// always had.
#[test]
fn a_menu_without_marks_builds_no_spelling_rows() {
    configure(default_config());
    let mut p = page(&[("input", "the cat")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    let at = field_point(&mut p.app, id, 5, 6);
    press(&mut p.app, at, MouseButton::Right);
    assert!(p.app.is_text_context_menu_open());
    let panel = p.app.text_menu_panel.as_ref().unwrap();
    assert!(panel.spell.is_none());
    let d = p.app.doc.as_ref().unwrap().borrow();
    let children = d.tree.get(panel.panel_id).unwrap().children.len();
    assert_eq!(children, 5, "four rows and a separator");
}
