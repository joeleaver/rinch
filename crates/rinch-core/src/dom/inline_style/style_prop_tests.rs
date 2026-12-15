//! [`StyleProp`]'s tests: one author's declarations over a node's own.

use super::tests::{names, value};
use super::*;
use crate::dom::NodeHandle;
use crate::dom::mock::MockDomDocument;
use crate::dom::traits::{DomDocument, DomTree};
use std::cell::RefCell;
use std::rc::Rc;

/// A node carrying its own declarations, the way a component's `render`
/// leaves its root.
fn node_with(style: &str) -> (Rc<RefCell<MockDomDocument>>, NodeHandle) {
    let doc = Rc::new(RefCell::new(MockDomDocument::new()));
    let id = doc.borrow_mut().create_element("div");
    let weak: std::rc::Weak<RefCell<dyn DomDocument>> = {
        let rc: Rc<RefCell<dyn DomDocument>> = doc.clone();
        Rc::downgrade(&rc)
    };
    let node = NodeHandle::new(id, weak);
    if !style.is_empty() {
        node.set_attribute("style", style);
    }
    (doc, node)
}

#[test]
fn an_empty_node_takes_the_authors_string_verbatim() {
    let (_doc, node) = node_with("");
    StyleProp::default().apply(&node, "color:red;gap:4px");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("color:red;gap:4px"),
        "nothing to compose with, so nothing to reformat"
    );
}

#[test]
fn a_collision_goes_to_the_later_author_and_the_rest_is_kept() {
    let (_doc, node) = node_with("--overlay-z: 517; margin: 8px");
    StyleProp::default().apply(&node, "margin: 0");
    let decls = split_declarations(&node.get_attribute("style").unwrap());
    assert_eq!(value(&decls, "--overlay-z"), Some("517"));
    assert_eq!(value(&decls, "margin"), Some("0"));
}

/// #1355: a property this author neither writes nor takes back keeps
/// every declaration it had, so the backend's validity-aware parser
/// decides the duplicate — Chrome drops `notacolor` while parsing and
/// computes blue. Collapsing it here kept the important invalid one,
/// which Stylo then rejected (black). The property this author *does*
/// write still collapses, and a re-run that takes it back leaves the
/// untouched duplicate alone as well.
#[test]
fn an_untouched_duplicate_reaches_the_backend_uncollapsed() {
    let (_doc, node) = node_with("color: notacolor !important; color: blue; gap: 1px; gap: 2px");
    let mut prop = StyleProp::default();
    prop.apply(&node, "gap: 4px");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("color: notacolor !important; color: blue; gap: 4px"),
    );
    prop.apply(&node, "margin: 0");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("color: notacolor !important; color: blue; gap: 2px; margin: 0"),
        "taking `gap` back restores the value it displaced; `color` is untouched"
    );
}

/// The whole point of the memory: a second `apply` replaces the first
/// one's declarations instead of stacking onto them, and gives back the
/// value each displaced.
#[test]
fn a_second_apply_undoes_the_first_without_touching_anyone_else() {
    let (_doc, node) = node_with("--overlay-z: 517; margin: 8px");
    let mut prop = StyleProp::default();
    prop.apply(&node, "margin: 0; padding: 4px");
    prop.apply(&node, "color: red");

    let decls = split_declarations(&node.get_attribute("style").unwrap());
    assert_eq!(
        value(&decls, "padding"),
        None,
        "a pure addition the author has stopped making goes away"
    );
    assert_eq!(
        value(&decls, "margin"),
        Some("8px"),
        "an override the author has stopped making hands the value back"
    );
    assert_eq!(value(&decls, "color"), Some("red"));
    assert_eq!(
        value(&decls, "--overlay-z"),
        Some("517"),
        "a property this author never declared is untouched throughout"
    );
}

/// A property the author keeps declaring is overwritten **where it
/// stands**, never removed and re-appended.
///
/// The position is the whole point: a longhand written by someone else
/// after this author's shorthand only wins while it stays after it, so a
/// re-apply that moved `margin` to the end would kill a `margin-top` that
/// had been applying since mount. Two declarations either side of it,
/// because a one-element list has no order to get wrong.
#[test]
fn a_property_the_author_keeps_declaring_holds_its_position() {
    let (_doc, node) = node_with("");
    let mut prop = StyleProp::default();
    prop.apply(&node, "margin: 0");
    // A second author adds a longhand after it, the way a `mt:` shorthand
    // does. This used to be spelled as a hand-written attribute — the whole
    // string, `margin: 0` included — because `MockDomDocument::set_style`
    // appended with no separator and could not compose one (#666). It
    // merges the way both real backends do now, so the second author is
    // written as the call it actually is. The macro fixture
    // `a_reactive_style_prop_does_not_demote_a_shorthand` drives the real
    // backend.
    node.set_style("margin-top", "8px");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("margin: 0; margin-top: 8px"),
        "the mock composes what a real backend's `set_style` produces"
    );

    prop.apply(&node, "margin: 0; color: red");
    let decls = split_declarations(&node.get_attribute("style").unwrap());
    assert_eq!(
        names(&decls),
        ["margin", "margin-top", "color"],
        "`margin` must keep its slot, or `margin-top` stops winning"
    );
}

/// A property somebody else has written since is not taken back. Reverting
/// it would be this author undoing a value they never saw.
#[test]
fn a_third_partys_write_is_not_taken_back() {
    let (_doc, node) = node_with("");
    let mut prop = StyleProp::default();
    prop.apply(&node, "color: red");
    // Somebody else restyles the same property — through `set_style`,
    // which the mock composes correctly since #666.
    node.set_style("color", "green");

    prop.apply(&node, "gap: 4px");
    let decls = split_declarations(&node.get_attribute("style").unwrap());
    assert_eq!(
        value(&decls, "color"),
        Some("green"),
        "the author stopped declaring `color`, but the value there is no \
         longer the one it wrote"
    );
    assert_eq!(value(&decls, "gap"), Some("4px"));
}

/// What a declaration reverts to survives re-runs that keep declaring it.
///
/// Three applies, because two cannot tell "carried forward" from "recorded
/// on the first apply and never consulted again".
#[test]
fn the_displaced_value_is_carried_across_re_runs() {
    let (_doc, node) = node_with("margin: 8px");
    let mut prop = StyleProp::default();
    prop.apply(&node, "margin: 0");
    prop.apply(&node, "margin: 1px");
    prop.apply(&node, "color: red");
    let decls = split_declarations(&node.get_attribute("style").unwrap());
    assert_eq!(
        value(&decls, "margin"),
        Some("8px"),
        "the value the FIRST apply displaced is what comes back"
    );
}

/// The verbatim path holds on a re-run too, while this author is still the
/// element's only one — so a reactive `style:` with nobody to compose with
/// reads back exactly as written on every fire, not just the first.
#[test]
fn a_re_run_with_no_second_author_is_still_verbatim() {
    let (_doc, node) = node_with("");
    let mut prop = StyleProp::default();
    prop.apply(&node, "color:red;gap:4px");
    prop.apply(&node, "color:blue;gap:4px");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("color:blue;gap:4px")
    );
    // …and it stops as soon as there IS a second author.
    node.set_attribute("style", "color:blue;gap:4px;margin: 0");
    prop.apply(&node, "color:green");
    let decls = split_declarations(&node.get_attribute("style").unwrap());
    assert_eq!(value(&decls, "margin"), Some("0"));
    assert_eq!(value(&decls, "color"), Some("green"));
    assert_eq!(
        value(&decls, "gap"),
        None,
        "gap was this author's, and it stopped declaring it"
    );
}

/// A declaration the caller adds lands *after* the ones already there, so
/// a caller longhand beats a component shorthand — which is the order CSS
/// gives a later declaration in the same block.
#[test]
fn an_added_declaration_lands_last() {
    let (_doc, node) = node_with("inset: 0");
    StyleProp::default().apply(&node, "left: 25px");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("inset: 0; left: 25px")
    );
}

/// An author that declares nothing removes only what it had declared.
#[test]
fn an_empty_string_clears_only_this_authors_declarations() {
    let (_doc, node) = node_with("--overlay-z: 517");
    let mut prop = StyleProp::default();
    prop.apply(&node, "color: red");
    prop.apply(&node, "");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("--overlay-z: 517")
    );
}

// ===== #711: property names are ASCII case-insensitive =====

/// Two spellings of one property collapse, and the survivor comes out
/// lowercased. Measured in Chrome 150: `style="color: blue; COLOR: red"`
/// computes red and serialises as `color: red;`.
///
/// Kills the mutant `let name = part[..colon].trim();` — the
/// `normalize_property_name` call dropped from `split_declarations`.
#[test]
fn a_property_name_is_ascii_case_insensitive() {
    let decls = split_declarations("color: blue; COLOR: red");
    assert_eq!(names(&decls), ["color"]);
    assert_eq!(value(&decls, "color"), Some("red"));

    // Every byte of the name, not just the first.
    let decls = split_declarations("MARGIN-LEFT: 5px; margin-left: 9px");
    assert_eq!(names(&decls), ["margin-left"]);
    assert_eq!(value(&decls, "margin-left"), Some("9px"));
}

/// A **custom** property is case-sensitive, so these stay two. Measured in
/// Chrome 150: `style="--Foo: 1px; --foo: 2px"` has `length === 2` and
/// `getPropertyValue` answers `1px` and `2px` respectively.
///
/// Kills the mutant that lowercases unconditionally — the
/// `starts_with("--")` arm of `normalize_property_name` removed.
#[test]
fn a_custom_property_name_is_case_sensitive() {
    let decls = split_declarations("--Foo: 1px; --foo: 2px");
    assert_eq!(names(&decls), ["--Foo", "--foo"]);
    assert_eq!(value(&decls, "--Foo"), Some("1px"));
    assert_eq!(value(&decls, "--foo"), Some("2px"));
}

/// A vendor prefix is an ordinary property name, not a custom one: a
/// single leading `-` does not opt out of the fold, only `--` does.
#[test]
fn one_leading_dash_is_not_a_custom_property() {
    let decls = split_declarations("-WEBKIT-line-clamp: 2; -webkit-line-clamp: 3");
    assert_eq!(names(&decls), ["-webkit-line-clamp"]);
    assert_eq!(value(&decls, "-webkit-line-clamp"), Some("3"));
}

/// The **value** that survives a collapse is the important one; the
/// **slot** is still the last declaration's.
///
/// Measured in Chrome 150, and the two halves disagree here on purpose:
/// `margin: 1px; color: red !important; gap: 2px; color: blue` serialises
/// as `margin: 1px; gap: 2px; color: red !important;` — `color` moved to
/// the end (the last declaration's position) carrying the first
/// declaration's value. A fixture with the duplicate already last could
/// not tell the two rules apart.
///
/// Kills the mutant `out.remove(at);` — the unconditional last-wins
/// collapse, i.e. the `is_important` arm dropped.
#[test]
fn an_important_value_survives_a_later_plain_declaration() {
    let decls = split_declarations("margin: 1px; color: red !important; gap: 2px; color: blue");
    assert_eq!(names(&decls), ["margin", "gap", "color"]);
    assert_eq!(value(&decls, "color"), Some("red !important"));

    // Across cases, which is #711's own shape.
    let decls = split_declarations("COLOR: red !important; color: blue");
    assert_eq!(names(&decls), ["color"]);
    assert_eq!(value(&decls, "color"), Some("red !important"));
}

/// Two importants collapse to the **last**, as two plain ones do — so the
/// rule is "important beats plain", not "the first important wins".
/// Chrome 150 serialises `color: red !important; color: blue !important`
/// as `color: blue !important;`.
///
/// Kills the mutant `if is_important(&displaced)` — priority compared on
/// the displaced value alone, without `&& !is_important(&value)`.
#[test]
fn two_important_declarations_collapse_to_the_last() {
    let decls = split_declarations("color: red !important; color: blue !important");
    assert_eq!(value(&decls, "color"), Some("blue !important"));
}

/// …and a plain declaration does not resurrect an earlier plain one.
/// The positive control for the fixture above: without it, an
/// `is_important` that answered `true` for everything would pass both.
#[test]
fn two_plain_declarations_still_collapse_to_the_last() {
    let decls = split_declarations("color: red; color: blue");
    assert_eq!(value(&decls, "color"), Some("blue"));
}

/// `!important` is recognised the loose way CSS spells it, and **only at
/// the top level** — the case that matters, because everything here is on
/// the round trip an author's whole attribute takes.
///
/// All four measured in Chrome 150: `red ! IMPORTANT` and `red !ImPoRtAnT`
/// both parse as important (`getPropertyPriority` answers `"important"`),
/// `content: "a !important"` does not (it serialises back intact beside an
/// overridable `color: blue`), and a custom property carries priority like
/// any other (`--x: 1 !important; --x: 2` keeps the `1`).
#[test]
fn an_important_flag_is_read_the_way_css_spells_it() {
    let loose = split_declarations("color: red ! IMPORTANT; color: blue");
    assert_eq!(value(&loose, "color"), Some("red ! IMPORTANT"));
    let mixed = split_declarations("color: red !ImPoRtAnT; color: blue");
    assert_eq!(value(&mixed, "color"), Some("red !ImPoRtAnT"));
    let tight = split_declarations("color: red!important; color: blue");
    assert_eq!(value(&tight, "color"), Some("red!important"));

    // Inside a *closed* string or bracket it is text. These agree with
    // Chrome but do not discriminate — see
    // `important_is_read_only_at_the_top_level` for the reason and the
    // fixture that does.
    let quoted = split_declarations(r#"content: "a !important"; content: "b""#);
    assert_eq!(value(&quoted, "content"), Some(r#""b""#));
    // A `!` *after* the brackets counts, though.
    let inside = split_declarations("background: url(a!important); background: none");
    assert_eq!(value(&inside, "background"), Some("none"));
    let outside = split_declarations("background: url(a)!important; background: none");
    assert_eq!(value(&outside, "background"), Some("url(a)!important"));

    // A custom property carries priority too.
    let custom = split_declarations("--x: 1 !important; --x: 2");
    assert_eq!(value(&custom, "--x"), Some("1 !important"));
}

/// The top-level rule, asserted **on [`is_important`] directly**, because
/// the collapse cannot see it.
///
/// A `!` inside a *closed* string or bracket always has the delimiter
/// after it, so a naive "does the value end in `!important`" answers
/// `false` there by accident and passes every fixture above. An *un*closed
/// one is the case that separates them — and it can never be the earlier
/// half of a duplicate, because an unterminated string or `url(` swallows
/// the `;` and everything after it, so the declaration carrying it is
/// always the last one in the block. Measured in Chrome 150:
/// `style='font-family: A, "b !important; font-family: Z'` is **one**
/// declaration whose priority is `""`, not two.
///
/// Kills the mutant `value.rfind('!')` — `is_important` without the
/// [`Scanner`]. The escaped case in
/// [`an_escaped_bang_is_not_a_priority_flag`] kills it through the
/// collapse as well, which is the only route that reaches a computed
/// value.
#[test]
fn important_is_read_only_at_the_top_level() {
    assert!(is_important("red !important"));
    assert!(is_important("url(a)!important"));
    assert!(!is_important("red"));

    // Closed delimiters — the naive suffix test agrees here, which is why
    // these are not on their own enough.
    assert!(!is_important(r#""a !important""#));
    assert!(!is_important("url(a!important)"));

    // Unclosed ones, where it does not.
    assert!(!is_important(r#"A, "b !important"#));
    assert!(!is_important("url(a!important"));
    assert!(!is_important("calc(1px !important"));
}

/// A `\` escapes the `!`, so this is not a priority flag and the later
/// plain declaration wins — measured in Chrome 150, where
/// `color: red \!important; color: blue` computes **blue** while the
/// unescaped twin computes red.
///
/// The escape is the one shape that is both non-top-level *and* able to
/// stand as the earlier half of a duplicate, since escaping a byte closes
/// nothing and swallows nothing. So this is the only fixture that kills
/// `value.rfind('!')` through an observable collapse.
#[test]
fn an_escaped_bang_is_not_a_priority_flag() {
    let decls = split_declarations(r"color: red \!important; color: blue");
    assert_eq!(value(&decls, "color"), Some("blue"));

    let unescaped = split_declarations("color: red !important; color: blue");
    assert_eq!(
        value(&unescaped, "color"),
        Some("red !important"),
        "positive control: the same pair without the escape"
    );
}

/// A comment between the value and its `!important` leaves the space that
/// keeps them two tokens, so the flag is still read. Chrome 150 agrees
/// (`color: red /*c*/ !important` has priority `"important"`).
#[test]
fn a_comment_before_important_does_not_hide_it() {
    let decls = split_declarations("color: red /*c*/ !important; color: blue");
    assert_eq!(value(&decls, "color"), Some("red   !important"));
}

/// `StyleProp` composes across cases too — every name it compares comes out
/// of the parser, so it inherits the rule rather than restating it.
///
/// The **first** assertion is the discriminating one: without the fold, a
/// `style:` prop spelled `COLOR` lands *beside* the element's own `color`
/// instead of over it. The revert half is asserted after it because the
/// revert alone is a fixed point — an unfolded `COLOR` is taken back by
/// removing the declaration it added, which reaches the same string by a
/// different route.
#[test]
fn a_style_prop_overwrites_the_other_case_of_its_own_property() {
    let (_doc, node) = node_with("color: red; gap: 4px");
    let mut prop = StyleProp::default();
    prop.apply(&node, "COLOR: blue");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("color: blue; gap: 4px")
    );
    prop.apply(&node, "");
    assert_eq!(
        node.get_attribute("style").as_deref(),
        Some("color: red; gap: 4px"),
        "and the value it displaced comes back, under the element's own \
         spelling"
    );
}

/// `normalize_property_name` borrows when there is nothing to change,
/// which is the overwhelmingly common case and the reason it returns a
/// `Cow`.
#[test]
fn a_lowercase_name_is_not_reallocated() {
    assert!(matches!(
        normalize_property_name("margin-left"),
        Cow::Borrowed(_)
    ));
    assert!(matches!(normalize_property_name("--Foo"), Cow::Borrowed(_)));
    assert!(matches!(
        normalize_property_name("MARGIN-left"),
        Cow::Owned(_)
    ));
}

/// A re-run with the declarations of the last one, over an attribute that
/// still reads as that run left it, writes nothing and reads nothing out
/// (#3389): on the verbatim path and on the merge path alike.
#[test]
fn an_unchanged_re_run_writes_nothing() {
    for own in ["", "--overlay-z: 517; margin: 8px"] {
        let (doc, node) = node_with(own);
        let mut prop = StyleProp::default();
        prop.apply(&node, "margin: 0; padding: 4px");
        let after_first = node.get_attribute("style");
        let before = doc.borrow().__op_counts();
        prop.apply(&node, "margin: 0; padding: 4px");
        let ops = doc.borrow().__op_counts().since(before);
        assert_eq!(ops.attribute_writes, 0, "own style {own:?}: no write");
        assert_eq!(ops.attribute_reads, 1, "own style {own:?}: one lent look");
        assert_eq!(node.get_attribute("style"), after_first);

        // And it still takes its declarations back afterwards.
        prop.apply(&node, "");
        let expected = (!own.is_empty()).then(|| own.to_string());
        assert_eq!(
            node.get_attribute("style").filter(|s| !s.is_empty()),
            expected,
            "own style {own:?}: the skipped run's memory is intact"
        );
    }
}

/// The skip is checked against what the node holds, not against what this
/// author last wrote: after another author's write, the same declarations
/// compose with it exactly as they would have without the skip.
#[test]
fn an_unchanged_re_run_after_another_authors_write_still_composes() {
    for own in ["", "--overlay-z: 517; margin: 8px"] {
        let (_doc, node) = node_with(own);
        let mut prop = StyleProp::default();
        prop.apply(&node, "margin: 0; padding: 4px");
        // Another author rewrites one of this author's declarations.
        let theirs = node
            .get_attribute("style")
            .unwrap()
            .replace("padding: 4px", "padding: 9px");
        node.set_attribute("style", &theirs);

        // What a fresh copy of the same memory makes of it: the answer
        // without any skip.
        let mut twin = prop.clone();
        let (_twin_doc, twin_node) = node_with(&theirs);
        twin.apply(&twin_node, "margin: 0; padding: 4px");

        prop.apply(&node, "margin: 0; padding: 4px");
        assert_eq!(
            node.get_attribute("style"),
            twin_node.get_attribute("style"),
            "own style {own:?}"
        );
        assert!(
            node.get_attribute("style")
                .unwrap()
                .contains("padding: 4px"),
            "own style {own:?}: the re-run lays its declaration on again"
        );
    }
}
