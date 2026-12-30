//! Suggestions that arrive after the menu has opened.

use super::*;

/// A checker that takes its time over suggestions.
struct Slow(HunspellChecker, std::time::Duration);

impl SpellChecker for Slow {
    fn check(&self, word: &str) -> bool {
        self.0.check(word)
    }
    fn suggest(&self, word: &str, max: usize) -> Vec<String> {
        std::thread::sleep(self.1);
        self.0.suggest(word, max)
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

/// Slow suggestions do not hold the press: past `menu_suggest_wait_ms` the
/// menu opens with "Add to dictionary" and the state says they are pending;
/// when they arrive (from the suggestion thread, through the app's inbox) the
/// open menu shows them, and the row the user had arrowed onto stays
/// highlighted.
#[test]
fn slow_suggestions_are_filled_in_when_they_arrive() {
    let slow = std::time::Duration::from_millis(800);
    configure(
        SpellcheckConfig::new()
            .checker(Slow(checker(), slow))
            .menu_suggest_wait_ms(50),
    );
    let mut p = page(&[("textarea", "the helo wrld")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    assert_eq!(field_marks(&mut p.app, id), ["helo", "wrld"]);

    spell::set_inline_jobs(false);
    let started = std::time::Instant::now();
    let at = field_point(&mut p.app, id, 5, 7);
    let mut actions = p.app.handle_event(
        PlatformEvent::MouseDown {
            x: at.0,
            y: at.1,
            button: MouseButton::Right,
        },
        VP,
        1.0,
    );
    let waited = started.elapsed();
    actions.extend(p.app.handle_event(
        PlatformEvent::MouseUp {
            x: at.0,
            y: at.1,
            button: MouseButton::Right,
        },
        VP,
        1.0,
    ));
    assert!(waited < slow, "the press waited {waited:?}");
    let s = p.app.text_edit_state().unwrap().spelling.unwrap();
    assert!(s.suggestions_pending && s.suggestions.is_empty());
    let mut lines = vec!["Add to dictionary".to_string(), "--".into()];
    lines.extend(edit_lines());
    assert_eq!(panel_lines(&p.app), lines);
    // The user arrows past "Add to dictionary" onto an edit row.
    key_with(&mut p.app, KeyCode::ArrowDown, Modifiers::default());
    assert_eq!(highlighted(&p.app), Some(TextEditAction::AddToDictionary));
    key_with(&mut p.app, KeyCode::ArrowDown, Modifiers::default());
    let edit_row = highlighted(&p.app).unwrap();
    assert!(EDIT_ROWS.contains(&edit_row), "{edit_row:?}");
    assert!(
        p.app
            .text_edit_state()
            .unwrap()
            .spelling
            .unwrap()
            .suggestions_pending
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while p.app.run_deferred_work() == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    spell::set_inline_jobs(true);
    assert!(p.app.is_text_context_menu_open());
    assert_eq!(
        panel_lines(&p.app)[..4],
        ["hello", "house", "--", "Add to dictionary"]
    );
    let s = p.app.text_edit_state().unwrap().spelling.unwrap();
    assert!(!s.suggestions_pending);
    assert_eq!(s.suggestions, ["hello", "house"]);
    assert_eq!(highlighted(&p.app), Some(edit_row), "the highlight is kept");
    let _ = actions;
}

/// A late answer lands only on the request it answers: one for an older
/// word, arriving while a newer word's suggestions are pending, changes
/// nothing, and the newer word's own answer is taken.
#[test]
fn an_old_late_fill_does_not_land_on_a_newer_word() {
    configure(default_config());
    let mut p = page(&[("textarea", "the helo wrld")], None);
    let id = p.fields[0];
    activate(&mut p.app, id);
    let at = field_point(&mut p.app, id, 5, 7);
    press(&mut p.app, at, MouseButton::Right);
    let old = p.app.text_spell.as_ref().unwrap().request;
    key_with(&mut p.app, KeyCode::Escape, Modifiers::default());
    let at = field_point(&mut p.app, id, 10, 12);
    press(&mut p.app, at, MouseButton::Right);
    let t = p.app.text_spell.as_mut().unwrap();
    assert_eq!(t.spelling.word, "wrld");
    let new = t.request;
    assert!(new > old);
    // Make the newer word's answer the one still awaited.
    t.spelling.suggestions_pending = true;
    t.spelling.suggestions.clear();

    p.app.text_spell_arrived(old, vec!["stale".into()]);
    let s = p.app.text_edit_state().unwrap().spelling.unwrap();
    assert!(s.suggestions_pending && s.suggestions.is_empty(), "{s:?}");

    p.app.text_spell_arrived(new, vec!["world".into()]);
    let s = p.app.text_edit_state().unwrap().spelling.unwrap();
    assert!(!s.suggestions_pending);
    assert_eq!(s.suggestions, ["world"]);
    assert_eq!(
        panel_lines(&p.app)[..3],
        ["world", "--", "Add to dictionary"]
    );
}
