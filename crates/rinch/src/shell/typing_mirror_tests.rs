//! The keyboard's copy of a field: what each of its calls does to the copy and
//! asks of the app, and who wins when the two differ.

use super::*;
use crate::app::typing::{Capitals, EnterKey, Keys, TypingTraits};

const TRAITS: TypingTraits = TypingTraits {
    keys: Keys::Text,
    enter: EnterKey::Return,
    capitals: Capitals::Sentences,
    autocorrect: true,
    spellcheck: true,
    secure: false,
};

/// A field's state, its selection marked by `|`s.
fn field(marked_up: &str) -> TypingState {
    let start = marked_up.find('|').expect("a caret");
    let end = marked_up.rfind('|').unwrap();
    let text = marked_up.replace('|', "");
    TypingState {
        field: 1,
        text,
        selection: start..if end == start { start } else { end - 1 },
        knows_text: true,
        composing: false,
        traits: TRAITS,
    }
}

fn mirror(marked_up: &str) -> TypingMirror {
    let mut mirror = TypingMirror::default();
    mirror.reconcile(&field(marked_up));
    mirror
}

/// The copy as [`field`] spells it, marked text in brackets.
fn show(m: &TypingMirror) -> String {
    let mut marks = vec![(m.selection.start, '|')];
    if !m.selection.is_empty() {
        marks.push((m.selection.end, '|'));
    }
    if let Some(r) = m.marked() {
        marks.extend([(r.start, '['), (r.end, ']')]);
    }
    marks.sort_by_key(|(at, mark)| (*at, *mark != '['));
    let mut out = String::new();
    let mut from = 0;
    for (at, mark) in marks {
        out += &m.text_in(from..at);
        out.push(mark);
        from = at;
    }
    out + &m.text_in(from..m.len())
}

fn insert(text: &str) -> TypingEdit {
    TypingEdit::Insert(text.into())
}

fn commit(text: &str) -> TypingEdit {
    TypingEdit::Commit(text.into())
}

fn preedit(text: &str, at: usize) -> TypingEdit {
    TypingEdit::Preedit(text.into(), Some((at, at)))
}

#[test]
fn typing_replaces_the_selection() {
    let mut m = mirror("a |cat| sat");
    assert_eq!(m.insert("d"), [insert("d")]);
    assert_eq!(show(&m), "a d| sat");
}

#[test]
fn return_and_tab_are_keys() {
    let mut m = mirror("a|");
    assert_eq!(m.insert("\n"), [TypingEdit::Return]);
    assert_eq!(m.insert("\t"), [TypingEdit::Tab]);
    m.set_marked("か", 1..1);
    assert_eq!(m.insert("\n"), [commit("か"), TypingEdit::Return]);
}

/// What the keyboard does at the space after a misspelling.
#[test]
fn a_correction_replaces_the_word_in_one_edit() {
    let mut m = mirror("say teh|");
    assert_eq!(
        m.replace(4..7, "the"),
        [TypingEdit::Select(4..7), insert("the")]
    );
    assert_eq!(show(&m), "say the|");
}

#[test]
fn a_correction_before_the_caret_leaves_it_in_its_word() {
    let mut m = mirror("teh cat sa|t");
    assert_eq!(
        m.replace(0..3, "these"),
        [
            TypingEdit::Select(0..3),
            insert("these"),
            TypingEdit::Select(12..12)
        ]
    );
    assert_eq!(show(&m), "these cat sa|t");
}

/// At the space after a word spelled right, UIKit replaces it all the same.
#[test]
fn a_word_replaced_by_itself_is_no_edit() {
    let mut m = mirror("one|");
    assert_eq!(m.replace(0..3, "one"), []);
    assert_eq!(show(&m), "one|");
}

/// UIKit's own calls for two spaces after a word.
#[test]
fn two_spaces_are_a_full_stop_only_where_corrections_are() {
    let spaces = |m: &mut TypingMirror| {
        m.insert(" ");
        m.replace(1..2, ".");
        m.insert(" ");
        show(m)
    };
    assert_eq!(spaces(&mut mirror("G|")), "G. |");
    let mut chart = field("G|");
    chart.traits.autocorrect = false;
    let mut m = TypingMirror::default();
    m.reconcile(&chart);
    assert_eq!(spaces(&mut m), "G  |");
}

#[test]
fn up_and_down_go_by_lines() {
    let m = mirror("one two\nsix\n\nlast|");
    // From `tw|o`: down to the end of a shorter line, and back up.
    assert_eq!(m.lines_from(6, 1), 11);
    assert_eq!(m.lines_from(10, -1), 2);
    assert_eq!(m.lines_from(10, 1), 12);
    assert_eq!(m.lines_from(12, 1), 13);
    assert_eq!(m.lines_from(6, 3), 17);
    // Past the first and the last.
    assert_eq!(m.lines_from(6, -1), 0);
    assert_eq!(m.lines_from(14, 1), 17);
}

#[test]
fn a_range_replaced_by_nothing_is_deleted() {
    let mut m = mirror("one two|");
    assert_eq!(
        m.replace(3..7, ""),
        [TypingEdit::Select(3..7), TypingEdit::Backspace]
    );
    assert_eq!(show(&m), "one|");
    assert_eq!(
        m.replace(1..1, ""),
        [TypingEdit::Select(1..1), TypingEdit::Select(3..3)]
    );
}

#[test]
fn a_composition_is_shown_whole_and_committed_once() {
    let mut m = mirror("x|y");
    assert_eq!(m.set_marked("に", 1..1), [preedit("に", 3)]);
    assert_eq!(m.set_marked("にほん", 3..3), [preedit("にほん", 9)]);
    assert_eq!(show(&m), "x[にほん|]y");
    // The candidate takes the reading's place, by either call.
    let mut by_range = mirror("x|y");
    by_range.set_marked("にほん", 3..3);
    assert_eq!(by_range.replace(1..4, "日本"), [commit("日本")]);
    assert_eq!(m.insert("日本"), [commit("日本")]);
    assert_eq!(show(&m), "x日本|y");
    assert_eq!(m.unmark(), []);
}

#[test]
fn a_composition_over_a_selection_takes_its_place() {
    let mut m = mirror("a |cat| sat");
    assert_eq!(
        m.set_marked("ね", 1..1),
        [TypingEdit::Backspace, preedit("ね", 3)]
    );
    assert_eq!(show(&m), "a [ね|] sat");
}

#[test]
fn a_composition_deleted_to_nothing_is_over() {
    let mut m = mirror("x|");
    m.set_marked("に", 1..1);
    assert_eq!(m.delete_backward(), [TypingEdit::Preedit("".into(), None)]);
    assert_eq!(show(&m), "x|");
    assert_eq!(m.set_marked("", 0..0), []);
}

#[test]
fn unmarking_keeps_the_text() {
    let mut m = mirror("x|");
    m.set_marked("nihon", 2..2);
    assert_eq!(show(&m), "x[ni|hon]");
    assert_eq!(m.unmark(), [commit("nihon")]);
    assert_eq!(show(&m), "xnihon|");
}

#[test]
fn the_cursor_moves_in_a_composition_and_ends_it_outside() {
    let mut m = mirror("ab|");
    m.set_marked("にほん", 3..3);
    assert_eq!(m.select(3..3), []);
    assert_eq!(show(&m), "ab[に|ほん]");
    assert_eq!(m.select(0..1), [commit("にほん"), TypingEdit::Select(0..1)]);
    // Asked for where it is already, nothing.
    assert_eq!(m.select(0..1), []);
}

#[test]
fn backspace_takes_a_whole_emoji_and_reports_the_start_too() {
    let mut m = mirror("a👍🏽|");
    assert_eq!(m.delete_backward(), [TypingEdit::Backspace]);
    assert_eq!(show(&m), "a|");
    m.delete_backward();
    assert_eq!(m.delete_backward(), [TypingEdit::Backspace]);
    assert_eq!(show(&m), "|");
}

/// UIKit counts UTF-16: half an emoji is asked for as easily as a letter.
#[test]
fn no_offset_splits_a_surrogate_pair_or_leaves_the_text() {
    let mut m = mirror("👍b|");
    assert_eq!(m.text_in(1..3), "👍b");
    assert_eq!(m.text_in(5..9), "");
    assert_eq!(m.select(1..99), [TypingEdit::Select(0..3)]);
}

/// A password field and the copy of it, `marked_up` as its bullets.
fn password(marked_up: &str) -> (TypingState, TypingMirror) {
    let mut secret = field(marked_up);
    secret.traits.secure = true;
    secret.traits.autocorrect = false;
    let mut m = TypingMirror::default();
    m.reconcile(&secret);
    (secret, m)
}

#[test]
fn a_password_is_bullets_to_the_keyboard() {
    let (mut secret, mut m) = password("|");
    assert_eq!(m.insert("p"), [insert("p")]);
    assert_eq!(show(&m), "\u{2022}|");
    (secret.text, secret.selection) = ("\u{2022}".into(), 3..3);
    assert_eq!(m.reconcile(&secret), Corrected::default());
}

/// A dead key composes in a password too, and the copy shows a bullet for it.
/// Each way out of the composition commits what was typed.
#[test]
fn a_composition_in_a_password_commits_what_was_typed() {
    let composing = || {
        let (_, mut m) = password("•|");
        assert_eq!(m.set_marked("´", 1..1), [preedit("´", 2)]);
        assert_eq!(show(&m), "•[•|]");
        m
    };
    assert_eq!(composing().unmark(), [commit("´")]);
    assert_eq!(composing().insert("\n"), [commit("´"), TypingEdit::Return]);
    assert_eq!(composing().insert("\t"), [commit("´"), TypingEdit::Tab]);
    // A caret set elsewhere, and a word replaced there.
    assert_eq!(
        composing().select(0..0),
        [commit("´"), TypingEdit::Select(0..0)]
    );
    assert_eq!(
        composing().replace(0..1, "x")[..2],
        [commit("´"), TypingEdit::Select(0..1)]
    );
    let mut m = composing();
    assert_eq!(m.insert("é"), [commit("é")]);
    assert_eq!(show(&m), "••|");
}

#[test]
fn backspace_in_a_password_shows_what_is_left_of_the_composition() {
    let (_, mut m) = password("•|");
    m.set_marked("né👍", 4..4);
    assert_eq!(m.delete_backward(), [preedit("né", 3)]);
    assert_eq!(show(&m), "•[••|]");
    assert_eq!(m.delete_backward(), [preedit("n", 1)]);
    assert_eq!(m.unmark(), [commit("n")]);
}

/// The cursor is a place in the text typed; a bullet is neither as many bytes
/// nor, for an emoji, as many units.
#[test]
fn the_cursor_in_a_passwords_composition_is_measured_on_its_text() {
    let (_, mut m) = password("•|");
    assert_eq!(m.set_marked("é👍x", 1..1), [preedit("é👍x", 2)]);
    assert_eq!(show(&m), "•[•|••]");
    assert_eq!(m.set_marked("é👍x", 3..3), [preedit("é👍x", 6)]);
    assert_eq!(show(&m), "•[••|•]");
    // Half the emoji, and past the end.
    let selected = |from, to| TypingEdit::Preedit("é👍x".into(), Some((from, to)));
    assert_eq!(m.set_marked("é👍x", 2..usize::MAX), [selected(2, 7)]);
    assert_eq!(show(&m), "•[•|••|]");
}

/// Its bullets are the same for another password of the length.
#[test]
fn a_password_replaced_by_one_as_long_is_an_edit() {
    let (_, mut m) = password("•••|");
    assert_eq!(
        m.replace(0..3, "abc"),
        [TypingEdit::Select(0..3), insert("abc")]
    );
    assert_eq!(show(&m), "•••|");
    assert_eq!(m.replace(0..3, "•••"), []);
}

#[test]
fn what_the_app_did_as_asked_corrects_nothing() {
    let mut m = mirror("say teh|");
    m.replace(4..7, "the");
    m.insert(" ");
    assert_eq!(m.reconcile(&field("say the |")), Corrected::default());
    m.set_marked("か", 1..1);
    let mut composing = field("say the |");
    composing.composing = true;
    assert_eq!(m.reconcile(&composing), Corrected::default());
    assert_eq!(show(&m), "say the [か|]");
}

#[test]
fn the_field_wins() {
    // A handler that writes capitals.
    let mut m = mirror("|");
    m.insert("a");
    let text = m.reconcile(&field("A|"));
    assert!(text.text);
    assert_eq!(show(&m), "A|");
    // A press.
    let moved = Corrected {
        text: false,
        selection: true,
    };
    assert_eq!(m.reconcile(&field("|A")), moved);
    // A composition the app ended, its text kept.
    m.set_marked("か", 1..1);
    assert!(m.reconcile(&field("か|A")).text);
    assert_eq!(show(&m), "か|A");
    // Another field with the same text.
    let mut other = field("か|A");
    other.field = 2;
    assert!(m.reconcile(&other).text);
}

/// A component that keeps its text to itself: the copy is what was typed.
#[test]
fn an_unknown_text_is_not_corrected() {
    let mut unknown = field("|");
    unknown.knows_text = false;
    let mut m = TypingMirror::default();
    m.reconcile(&unknown);
    m.insert("a");
    assert_eq!(m.reconcile(&unknown), Corrected::default());
    assert_eq!(show(&m), "a|");
}
