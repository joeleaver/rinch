use super::*;
use crate::StringDocument;

#[test]
fn test_insert_text() {
    let mut state = EditableState::new(StringDocument::new());
    state.execute(EditCommand::InsertText("hello".to_string()));
    assert_eq!(state.document.to_text(), "hello");
    assert_eq!(state.selection.head.0, 5);
}

#[test]
fn test_delete_backward() {
    let mut state = EditableState::new(StringDocument::with_text("hello"));
    state.selection = Selection::cursor(5);
    state.execute(EditCommand::DeleteBackward);
    assert_eq!(state.document.to_text(), "hell");
}

#[test]
fn test_delete_selection() {
    let mut state = EditableState::new(StringDocument::with_text("hello world"));
    state.selection = Selection::new(0, 6);
    state.execute(EditCommand::DeleteBackward);
    assert_eq!(state.document.to_text(), "world");
}

#[test]
fn test_undo_redo() {
    let mut state = EditableState::new(StringDocument::new());
    state.execute(EditCommand::InsertText("hello".to_string()));
    assert_eq!(state.document.to_text(), "hello");

    state.execute(EditCommand::Undo);
    assert_eq!(state.document.to_text(), "");

    state.execute(EditCommand::Redo);
    assert_eq!(state.document.to_text(), "hello");
}

/// Typing over a selection deletes and inserts; one undo brings the
/// selected text back and one redo retypes (#288).
#[test]
fn replacing_a_selection_is_one_undo_step() {
    let mut state = EditableState::new(StringDocument::with_text("hello world"));
    state.selection = Selection::new(6, 11);
    state.execute(EditCommand::InsertText("there".into()));
    assert_eq!(state.document.to_text(), "hello there");
    state.execute(EditCommand::Undo);
    assert_eq!(state.document.to_text(), "hello world");
    state.execute(EditCommand::Redo);
    assert_eq!(state.document.to_text(), "hello there");
    assert_eq!(state.selection, Selection::cursor(11));
}

/// A host folds a command and what followed it into one step; the group
/// undoes last-first, so an insert followed by a rewrite of it comes back
/// out in the right order (#288).
#[test]
fn a_host_group_undoes_last_first() {
    let mut state = EditableState::new(StringDocument::new());
    state.execute(EditCommand::InsertText("x".into()));
    let mark = state.undo_stack.mark();
    state.execute(EditCommand::InsertText("a".into()));
    state.adopt_text("xA");
    state.group_undo_since(mark);
    assert_eq!(state.document.to_text(), "xA");

    state.execute(EditCommand::Undo);
    assert_eq!(
        state.document.to_text(),
        "x",
        "the keystroke and its rewrite"
    );
    state.execute(EditCommand::Undo);
    assert_eq!(state.document.to_text(), "");
    state.execute(EditCommand::Redo);
    state.execute(EditCommand::Redo);
    assert_eq!(state.document.to_text(), "xA");
    assert_eq!(state.selection, Selection::cursor(2));
}

/// Undo and redo are not pushes: a mark taken before one groups nothing it
/// did.
#[test]
fn undo_and_redo_do_not_move_the_mark() {
    let mut state = EditableState::new(StringDocument::new());
    state.execute(EditCommand::InsertText("a".into()));
    state.execute(EditCommand::InsertText("b".into()));
    let mark = state.undo_stack.mark();
    state.execute(EditCommand::Undo);
    state.execute(EditCommand::Redo);
    assert_eq!(state.undo_stack.mark(), mark);
    state.group_undo_since(mark);
    state.execute(EditCommand::Undo);
    assert_eq!(state.document.to_text(), "a", "still two separate steps");
}

#[test]
fn test_select_all() {
    let mut state = EditableState::new(StringDocument::with_text("hello"));
    state.execute(EditCommand::SelectAll);
    assert_eq!(state.selection.start().0, 0);
    assert_eq!(state.selection.end().0, 5);
}

/// A word delete never crosses a line break (#951's review): right beside
/// one it takes the break alone, and further along it stops at it.
#[test]
fn a_word_delete_stops_at_a_line_break() {
    let run = |text: &str, at: usize, cmd: EditCommand| {
        let mut state = EditableState::new(StringDocument::with_text(text));
        state.selection = Selection::cursor(at);
        state.execute(cmd);
        state.document.to_text()
    };
    assert_eq!(run("ab \n", 4, EditCommand::DeleteWordBackward), "ab ");
    assert_eq!(run("a\nb", 2, EditCommand::DeleteWordBackward), "ab");
    assert_eq!(
        run("ab\n  cd", 7, EditCommand::DeleteWordBackward),
        "ab\n  "
    );
    assert_eq!(run("ab\n   ", 6, EditCommand::DeleteWordBackward), "ab\n");
    assert_eq!(run("ab\ncd", 2, EditCommand::DeleteWordForward), "abcd");
    assert_eq!(
        run("ab   \ncd", 2, EditCommand::DeleteWordForward),
        "ab\ncd"
    );
    assert_eq!(run("one two", 7, EditCommand::DeleteWordBackward), "one ");
}
