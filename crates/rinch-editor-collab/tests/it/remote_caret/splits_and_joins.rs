//! A split or a join of the caret's paragraph, as this editor writes one: the caret goes with
//! its character though the CRDT holds it as another one.

use super::*;

/// What the caret's paragraphs read once a peer pressed Enter after `split` in `text`
/// and `X` was typed at a caret after `caret`, `below` standing under them.
fn split_and_type(text: &str, caret: &str, split: &str, below: &[&str]) -> Vec<String> {
    let mut blocks = vec![text];
    blocks.extend(below);
    let (mut me, mut them) = paragraphs(&blocks);
    me.put_caret_after(caret);
    them.put_caret_after(split);
    them.enter();
    me.takes_all_of(&mut them);
    me.type_text("X");
    let mut texts = me.texts();
    texts.truncate(2);
    texts
}

/// The projection writes the shorter half of a split anew, so the caret's character is
/// another one in the CRDT.
#[test]
fn a_caret_in_the_half_of_a_split_written_anew_stays_with_its_character() {
    const TEXT: &str = "one two three four";
    for below in [&[][..], &["last"][..]] {
        let split = |caret, at| split_and_type(TEXT, caret, at, below);
        // The tail is the shorter half.
        assert_eq!(split("four", "three"), ["one two three", " fourX"]);
        assert_eq!(split("fo", "three"), ["one two three", " foXur"]);
        assert_eq!(split("four", "fou"), ["one two three fou", "rX"]);
        assert_eq!(split("three", "three"), ["one two threeX", " four"]);
        assert_eq!(split("two", "three"), ["one twoX three", " four"]);
        // The head is.
        assert_eq!(split("one", "one two"), ["oneX two", " three four"]);
        assert_eq!(split("", "one"), ["Xone", " two three four"]);
        assert_eq!(split("o", "o"), ["oX", "ne two three four"]);
        assert_eq!(split("one", "one"), ["oneX", " two three four"]);
        assert_eq!(split("four", "one"), ["one", " two three fourX"]);
    }
}

#[test]
fn a_caret_after_an_emoji_that_moved_stays_after_it() {
    let texts = split_and_type("one two \u{1f600}\u{1f680} ab", "\u{1f680}", "two", &[]);
    assert_eq!(texts, ["one two", " \u{1f600}\u{1f680}X ab"]);
}

#[test]
fn a_caret_in_a_moved_half_stays_through_several_changes_in_one_update() {
    let (mut me, mut them) = paragraphs(&["first", "one two three four", "last"]);
    me.put_caret_after("four");
    them.type_after("one", " and");
    them.put_caret_after("three");
    them.enter();
    them.type_text("so");
    them.type_after("last", " of all");
    them.enter();
    them.type_text("more");
    them.type_after("first", "!");
    me.takes_all_of(&mut them);
    me.type_text("X");
    let want = [
        "first!",
        "one and two three",
        "so fourX",
        "last of all",
        "more",
    ];
    assert_eq!(me.texts(), want);
}

/// One paragraph, changed on both sides of the caret.
#[test]
fn a_caret_between_two_changes_of_its_paragraph_stays_between_them() {
    let (mut me, mut them) = paragraphs(&["one two three four"]);
    me.put_caret_after("two");
    them.type_after("one", "!");
    them.type_after("three", "!");
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["one! twoX three! four"]);
}

#[test]
fn a_caret_in_a_line_joined_to_the_one_above_goes_with_its_text() {
    for (line, caret) in [("the tail", "the ta"), ("ab", "a"), ("ab", "ab")] {
        let (mut me, mut them) = paragraphs(&["one two three", line, "last"]);
        me.put_caret_after(caret);
        let (start, _) = blocks(&them.state.doc)[1];
        them.edit(|tr| {
            tr.delete(start - 2, start).unwrap();
        });
        them.type_after("last", "!");
        me.takes_all_of(&mut them);
        me.type_text("X");
        let typed = format!("one two three{caret}X{}", &line[caret.len()..]);
        assert_eq!(me.texts(), [typed.as_str(), "last!"]);
    }
}

/// One half is written anew, and nothing shows that it is my text: a caret at the head.
#[test]
fn a_selection_split_by_a_peer_is_a_caret_where_its_head_was() {
    for backwards in [false, true] {
        for text in ["one two three four", "one two three four five six seven"] {
            let (mut me, mut them) = paragraphs(&[text]);
            let ends = |peer: &Peer| {
                let (from, to) = (peer.after("two "), peer.after("fou"));
                if backwards { (to, from) } else { (from, to) }
            };
            let (anchor, head) = ends(&me);
            me.select(anchor, head);
            them.put_caret_after("three");
            them.enter();
            me.takes_all_of(&mut them);
            let now = &me.state.selection;
            let head = ends(&me).1;
            assert_eq!((now.anchor().0, now.head().0), (head, head), "{text}");
        }
    }
}

/// Text a peer deleted is not looked for in what it wrote elsewhere, however alike.
#[test]
fn a_caret_whose_character_was_deleted_stays_where_that_was() {
    let (mut me, mut them) = paragraphs(&["one two t", "last"]);
    me.put_caret_after("two t");
    let end = them.after("two t");
    them.edit(|tr| {
        tr.delete(end - 1, end).unwrap();
    });
    them.put_caret_after("two ");
    them.enter();
    them.type_text("the box is at");
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["one two X", "the box is at", "last"]);
}

/// What the peer types right after it pressed Enter, or in the line it joined.
#[test]
fn a_caret_goes_with_its_text_when_the_peer_types_on() {
    let (mut me, mut them) = paragraphs(&["one two three four", "last"]);
    me.put_caret_after("fo");
    them.put_caret_after("three");
    them.enter();
    them.type_text("so");
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["one two three", "so foXur", "last"]);

    let (mut me, mut them) = paragraphs(&["one two three", "four", "last"]);
    me.put_caret_after("fo");
    let start = them.after("one two three") + 2;
    them.cut(start - 2, start);
    them.type_text(" and ");
    them.type_after("last", "!");
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["one two three and foXur", "last!"]);
}

/// A split of a list item, whose halves are blocks of two items.
#[test]
fn a_caret_in_a_split_list_item_goes_with_its_text() {
    let (mut me, mut them) = from_html("<ul><li><p>one two three</p></li></ul><p>last</p>");
    me.put_caret_after("thr");
    them.put_caret_after("two");
    them.enter();
    them.type_after("last", "!");
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["one two", " thrXee", "last!"]);
}

/// A paragraph made a list item is deleted and written again in the list.
#[test]
fn a_caret_in_a_paragraph_made_a_list_item_goes_with_it() {
    let (mut me, mut them) = paragraphs(&["first", "second", "last"]);
    me.put_caret_after("sec");
    them.put_caret_after("second");
    let next = them.state.run("toggleBulletList").unwrap();
    them.commit(next);
    them.type_after("last", "!");
    them.enter();
    me.takes_all_of(&mut them);
    me.type_text("X");
    assert_eq!(me.texts(), ["first", "secXond", "last!", ""]);
}

/// Split, undone, redone and undone again, one exchange each.
#[test]
fn a_caret_stays_with_its_text_through_a_split_undone_and_redone() {
    let (mut me, mut them) = paragraphs(&["one two three four", "last"]);
    me.put_caret_after("four");
    them.put_caret_after("three");
    them.enter();
    for command in [None, Some("undo"), Some("redo"), Some("undo")] {
        if let Some(command) = command {
            let next = them.state.run(command).unwrap();
            them.commit(next);
        }
        me.takes_all_of(&mut them);
        assert_eq!(me.state.selection.head().0, me.after("four"), "{command:?}");
    }
}
