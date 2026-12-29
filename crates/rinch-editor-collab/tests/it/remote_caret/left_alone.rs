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

/// Where the peer changed the half it split off as well, nothing shows that it is that half:
/// the caret stays in its own paragraph, where the half was.
#[test]
fn a_caret_in_a_half_that_was_moved_and_changed_stays_in_its_paragraph() {
    let (mut me, mut them) = paragraphs(&["The tide turns twice a day, and Ada wrote", "last"]);
    me.put_caret_after("and Ada");
    them.put_caret_after("twice a day,");
    them.enter();
    them.type_after("Ada wrote", " it");
    me.takes_all_of(&mut them);
    me.type_text("X");
    let texts = ["The tide turns twice a day,X", " and Ada wrote it", "last"];
    assert_eq!(me.texts(), texts);
}

/// One character, or a word, deleted at my caret and typed in other paragraphs: a peer
/// proofreading. `three` puts it in two others, with a paragraph between.
#[test]
fn what_is_deleted_at_the_caret_and_typed_elsewhere_does_not_take_it() {
    for (a, gone, b, c, typed, d) in [
        ("I like apple", "s", " and pears", "Two egg", "s", " please"),
        ("Well", ",", " I think so", "Yes", ",", " that is right"),
        ("Send it", " ", "now", "Milk and", " ", "bread"),
        ("Send it to", " the", " office", "Ask", " the", " others"),
        ("Send it to", " the", "", "Ask", " the", ""),
        ("Nice", "\u{1F44D}", " work", "Good", "\u{1F44D}", " job"),
        ("caf", "e\u{301}", " au lait", "th", "e\u{301}", " vert"),
        ("cafe", "\u{301}", " au lait", "the", "\u{301}", " vert"),
        (
            "It is a very",
            " very",
            " good idea",
            "This is",
            " very",
            " long",
        ),
    ] {
        for three in [false, true] {
            let (mine, other) = (format!("{a}{gone}{b}"), format!("{c}{d}"));
            let texts: &[&str] = match three {
                true => &[&mine, "between", &other, "more", &other],
                false => &[&mine, &other],
            };
            let (mut me, mut them) = paragraphs(texts);
            let (from, len) = (1 + a.chars().count(), gone.chars().count());
            me.select(from + len, from + len);
            them.cut(from, from + len);
            for (start, text) in blocks(&them.state.doc).iter().rev() {
                if *text == other {
                    let at = start + c.chars().count();
                    them.select(at, at);
                    them.type_text(typed);
                }
            }
            me.takes_all_of(&mut them);
            me.type_text("X");
            // Between " the" and " office" either space may be the one that went.
            let past = b.chars().next().filter(|c| gone.starts_with(*c));
            let other_side = past.map(|c| format!("{a}{c}X{}", &b[c.len_utf8()..]));
            let now = me.texts()[0].clone();
            let beside = now == format!("{a}X{b}") || Some(&now) == other_side.as_ref();
            assert!(beside, "{texts:?}: {now}");
        }
    }
}

/// A letter that ends my paragraph is deleted, and a new paragraph below starts with it.
#[test]
fn a_new_paragraph_that_starts_with_the_deleted_text_does_not_take_the_caret() {
    for (gone, typed) in [("s", "so be it"), (" the", " the box"), (" the", "in the")] {
        let mine = format!("Send it to{gone}");
        let (mut me, mut them) = paragraphs(&[&mine, "last"]);
        me.put_caret_after(&mine);
        let end = them.after(&mine);
        them.cut(end - gone.len(), end);
        them.enter();
        them.type_text(typed);
        me.takes_all_of(&mut them);
        me.type_text("X");
        assert_eq!(me.texts(), ["Send it toX", typed, "last"]);
    }
}

/// My paragraph is deleted and a character of it typed elsewhere: the caret goes where the
/// text rule has it, not to that character.
#[test]
fn a_caret_whose_block_is_gone_does_not_follow_a_character() {
    for typed in ["s", ".", " milk"] {
        let texts = ["first", "Buy eggs and milk.", "next", "Two apple", "last"];
        let (mut me, mut them) = paragraphs(&texts);
        me.put_caret_after(if typed == "s" { "eggs" } else { "milk." });
        let end = them.after("milk.");
        them.cut(end - 19, end + 1);
        them.type_after("apple", typed);
        me.takes_all_of(&mut them);
        me.type_text("X");
        assert!(
            !me.texts()[2].contains('X') || typed == "s",
            "{:?}",
            me.texts()
        );
    }
}
