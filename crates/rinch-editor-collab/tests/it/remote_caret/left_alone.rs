//! Where a caret or a selection does **not** go: into other text that shares some letters
//! with what a peer deleted at it, and to a place outside any text.

use super::*;

/// Every paragraph once a peer deleted `gone` from the end of `mine`, where my caret is,
/// and typed `typed` after `other`, in one update, and I typed an X.
fn deleted_here_and_typed_there(mine: &str, gone: &str, other: &str, typed: &str) -> Vec<String> {
    let (mut me, mut them) = paragraphs(&[mine, other]);
    me.put_caret_after(mine);
    let end = them.after(mine);
    them.edit(|tr| {
        tr.delete(end - gone.chars().count(), end).unwrap();
    });
    them.type_after(other, typed);
    me.takes_all_of(&mut them);
    me.type_text("X");
    me.texts()
}

/// The same few letters elsewhere are not the deleted text moved there.
#[test]
fn a_common_word_typed_elsewhere_does_not_take_the_caret() {
    let the = "Send it to the";
    for (mine, gone, typed) in [
        (the, " to the", ". Ask the others"),
        // All that was deleted is a word of what was typed, or ends both.
        (the, " the", ". Ask the others"),
        (the, " the", " for the"),
        (
            "We could meet at the office",
            " at the office",
            " is in the office today",
        ),
    ] {
        let kept = mine.strip_suffix(gone).unwrap();
        assert_eq!(
            deleted_here_and_typed_there(mine, gone, "Milk", typed),
            [format!("{kept}X"), format!("Milk{typed}")]
        );
    }
}

/// Ordinary sentences: a peer deletes the two words around my caret and types another
/// sentence after the other paragraph, or in a new one below it.
#[test]
fn a_caret_among_deleted_words_stays_in_its_paragraph() {
    const SENTENCES: [&str; 8] = [
        "Please send the draft to Anna before lunch.",
        "We could meet at the office on Friday.",
        "The train leaves at nine and takes two hours.",
        "Turn left at the bakery and keep going.",
        "Our guests arrive late in the evening.",
        "Remember to water the plants on the balcony.",
        "There is still some cake in the fridge.",
        "They walked along the river until it got dark.",
    ];
    for (i, mine) in SENTENCES.iter().enumerate() {
        let gaps: Vec<usize> = mine.match_indices(' ').map(|(at, _)| at).collect();
        for (j, typed) in SENTENCES.iter().enumerate().filter(|(j, _)| *j != i) {
            let other = SENTENCES[(i + j + 1) % SENTENCES.len()];
            for (gap, new_paragraph) in gaps.windows(3).zip([false, true].into_iter().cycle()) {
                let (mut me, mut them) = paragraphs(&[mine, other]);
                me.select(2 + gap[1], 2 + gap[1]);
                them.edit(|tr| {
                    tr.delete(1 + gap[0], 1 + gap[2]).unwrap();
                });
                let (start, text) = blocks(&them.state.doc)[1].clone();
                them.select(start + text.len(), start + text.len());
                if new_paragraph {
                    them.enter();
                }
                them.type_text(typed);
                me.takes_all_of(&mut them);
                me.type_text("X");
                // Not always right between the words: "the draft to" that becomes "to" may
                // have lost "he draft t".
                let texts = me.texts();
                assert!(texts[0].contains('X'), "{typed:?} typed: {texts:?}");
                let want = format!("{}{}", &mine[..gap[0]], &mine[gap[2]..]);
                assert_eq!(texts[0].replace('X', ""), want);
            }
        }
    }
}

/// The other side of it: a half that did move is followed though the peer typed at both
/// its ends and in it.
#[test]
fn a_caret_in_a_moved_half_stays_through_edits_of_that_half() {
    let (mut me, mut them) = paragraphs(&["The tide turns twice a day, and Ada wrote", "last"]);
    me.put_caret_after("and Ada");
    them.put_caret_after("twice a day,");
    them.enter();
    them.type_text("Later");
    them.type_after("Ada wr", "r");
    them.type_after("ote", " it");
    me.takes_all_of(&mut them);
    me.type_text("X");
    let half = "Later and AdaX wrrote it";
    assert_eq!(me.texts(), ["The tide turns twice a day,", half, "last"]);
}

/// A peer deletes the paragraph one end of my selection is in, with rules around it: the
/// end stays in text, and typing over the selection takes no rule it did not hold.
#[test]
fn a_selection_into_a_deleted_paragraph_beside_a_rule_ends_in_text() {
    // The blocks (a dash is a rule), the two ends of the selection, and the blocks once an
    // X is typed over it.
    type Case = (
        &'static [&'static str],
        &'static str,
        &'static str,
        &'static [&'static str],
    );
    let cases: [Case; 5] = [
        (
            &["one two", "gone", "-", "last"],
            "one",
            "go",
            &["oneX", "-", "last!"],
        ),
        (
            &["one", "-", "gone", "two", "last"],
            "go",
            "tw",
            &["one", "-", "Xo", "last!"],
        ),
        (
            &["one two", "-", "gone", "-", "last"],
            "one",
            "go",
            &["oneX", "-", "-", "last!"],
        ),
        (
            &["one", "-", "gone", "-", "two", "last"],
            "go",
            "tw",
            &["one", "-", "-", "Xo", "last!"],
        ),
        // A selection wholly in what is gone.
        (
            &["-", "gone", "-", "last"],
            "g",
            "go",
            &["-", "-", "Xlast!"],
        ),
    ];
    for (texts, from, to, want) in cases {
        for backwards in [false, true] {
            let (mut me, mut them) = pair(|s| {
                let block = |t: &&str| match *t {
                    "-" => s.branch("horizontal_rule", Fragment::empty()).unwrap(),
                    text => para(s, text),
                };
                texts.iter().map(block).collect()
            });
            let (from, to) = (me.after(from), me.after(to));
            let (anchor, head) = if backwards { (to, from) } else { (from, to) };
            me.select(anchor, head);
            let end = them.after("gone");
            them.edit(|tr| {
                tr.delete(end - 5, end + 1).unwrap();
            });
            them.type_after("last", "!");
            me.takes_all_of(&mut them);
            let now = &me.state.selection;
            for end in [now.anchor(), now.head()] {
                let at = me.state.doc.resolve(end).unwrap();
                assert!(at.parent().is_textblock(), "{texts:?}: {now:?}");
            }
            me.type_text("X");
            let doc = &me.state.doc;
            let left: Vec<String> = (0..doc.child_count())
                .map(|i| match doc.child(i) {
                    rule if rule.is_leaf() => "-".to_string(),
                    block => block.child(0).text().unwrap().to_string(),
                })
                .collect();
            assert_eq!(left, want, "{texts:?} backwards {backwards}");
        }
    }
}
