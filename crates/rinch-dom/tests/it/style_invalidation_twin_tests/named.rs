//! The named scenarios: one per selector shape × mutation that an earlier
//! invalidation got wrong or that the current one could plausibly get wrong.

use super::*;

// ── Named scenarios ────────────────────────────────────────────────────────

/// `.a + .b` and `.a ~ .c`: a class change on an earlier sibling restyles the
/// later ones (Chrome: the `+` target flips with the class). Siblings were
/// never reached before.
#[test]
fn a_class_change_reaches_later_siblings() {
    scenario(
        "sibling class",
        row(&[&[], &["b"], &["c"], &["c"]]),
        &[
            Op::ToggleClass(1, "a"),
            Op::ToggleClass(1, "a"),
            Op::ToggleClass(2, "a"),
        ],
    );
}

/// Inserting, removing and moving elements moves `:nth-child`, `:first-child`,
/// `:last-child`, `:only-child`, `:nth-last-child` and `+` targets among the
/// siblings that stay (Chrome: `li:last-child` moves to an appended `li`).
#[test]
fn insertions_and_removals_restyle_structural_siblings() {
    scenario(
        "structure",
        row(&[&["b"], &["b"]]),
        &[
            Op::Insert {
                parent: 0,
                index: 0,
                tag: "div",
                classes: vec!["a"],
            },
            Op::Insert {
                parent: 0,
                index: 9,
                tag: "div",
                classes: vec!["b"],
            },
            Op::Insert {
                parent: 0,
                index: 2,
                tag: "span",
                classes: vec![],
            },
            Op::Remove(1),
            Op::Move {
                node: 2,
                parent: 0,
                index: 0,
            },
            Op::Remove(2),
        ],
    );
}

/// A move between two connected positions, as a keyed `for` reorder makes
/// one (#914): `:nth-child`, `:first-/:last-child`, `+`, `~`,
/// `:nth-last-child` and `:only-child` all read the moved node's position,
/// in one parent, and a move to another parent changes what it inherits
/// (`.d { color }`) and which descendant rules match (`.a .b`, `.c .a`).
#[test]
fn moves_between_connected_positions_restyle_what_they_reach() {
    let mut spec = row(&[&["a"], &["b"], &["c"], &["b"], &["d"]]);
    // A second parent, `.d`, holding one child with a `.b` child of its own.
    let d_kid = spec.add(5, 0, "div", &["c"]);
    spec.add(d_kid, 0, "div", &["b"]);
    scenario(
        "in-place moves",
        spec,
        &[
            // Last to first, in one parent.
            Op::MoveInPlace {
                node: 4,
                parent: 0,
                index: 0,
            },
            // First to the middle.
            Op::MoveInPlace {
                node: 4,
                parent: 0,
                index: 2,
            },
            // Into `.d`: inherits its colour, and `.c .a` now matches.
            Op::MoveInPlace {
                node: 1,
                parent: d_kid,
                index: 0,
            },
            // Back out, to the end.
            Op::MoveInPlace {
                node: 1,
                parent: 0,
                index: 9,
            },
            // `.c` (with its `.b` child) moved to after `.a`: `.a ~ .c`,
            // `.a + .b` change for the siblings and the moved subtree.
            Op::MoveInPlace {
                node: 3,
                parent: 0,
                index: 1,
            },
        ],
    );
}

/// `:empty` flips with a text child's text and with an element child
/// (Chrome: an empty text node keeps an element `:empty`).
#[test]
fn empty_follows_text_and_children() {
    scenario(
        "empty",
        row(&[&["d"], &["d"]]),
        &[
            Op::SetText(1, ""),
            Op::SetText(1, "t"),
            Op::SetText(1, ""),
            Op::Insert {
                parent: 2,
                index: 0,
                tag: "span",
                classes: vec![],
            },
            Op::Remove(3),
        ],
    );
}

/// `.a:hover .c`: hover on an ancestor restyles a matching descendant, and
/// `.b:hover` only the element itself; `:hover + .d` a sibling.
#[test]
fn hover_reaches_exactly_what_depends_on_it() {
    let mut s = row(&[&["a"], &["d"]]);
    let c = s.add(1, 0, "div", &["c"]);
    s.add(c, 0, "span", &["b"]);
    scenario(
        "hover",
        s,
        &[
            Op::Hover(Some(1)),
            Op::Hover(Some(4)),
            Op::Hover(Some(2)),
            Op::Hover(None),
            // Re-cascading the `.a` element alone (a class that changes only
            // reset properties, so nothing under it is re-matched) must not
            // lose the `:hover` sensitivity its descendant's matching recorded
            // on it.
            Op::ToggleClass(1, "f"),
            Op::Hover(Some(1)),
            Op::Hover(None),
        ],
    );
}

/// `input:checked + .b`, `input:disabled ~ .c`, `:disabled`, and a disabled
/// `<fieldset>` disabling the controls inside it.
#[test]
fn checked_and_disabled_reach_siblings_and_descendants() {
    let mut s = Spec::new();
    let inp = s.add(0, 0, "input", &[]);
    s.add(0, 1, "div", &["b"]);
    s.add(0, 2, "div", &["c"]);
    let fs = s.add(0, 3, "fieldset", &[]);
    s.add(fs, 0, "input", &[]);
    scenario(
        "checked/disabled",
        s,
        &[
            Op::SetAttr(inp, "checked", ""),
            Op::SetAttr(inp, "disabled", ""),
            Op::RemoveAttr(inp, "checked"),
            Op::SetAttr(fs, "disabled", ""),
            Op::RemoveAttr(fs, "disabled"),
        ],
    );
}

/// Attribute selectors: presence, `=`, `^=`, the `i` flag, an ancestor
/// attribute, `attr()` in generated content, and ids on either side.
#[test]
fn attribute_and_id_selectors() {
    let mut s = row(&[&["a"], &[]]);
    s.add(1, 0, "div", &["a"]);
    s.add(1, 1, "div", &["b"]);
    scenario(
        "attributes",
        s,
        &[
            Op::SetAttr(1, "data-x", "1"),
            Op::SetAttr(1, "data-x", "2"),
            Op::SetAttr(1, "data-x", "Y"),
            Op::RemoveAttr(1, "data-x"),
            Op::SetAttr(2, "id", "i1"),
            Op::SetAttr(4, "id", "i2"),
            Op::RemoveAttr(2, "id"),
            // An inline style is the element's own declarations: no selector
            // names it, and its element restyles (and, since `color`
            // inherits, its children).
            Op::SetAttr(1, "style", "color: rgb(9, 9, 9)"),
            Op::SetAttr(1, "style", "color: rgb(9, 9, 8); padding-left: 2px"),
            Op::RemoveAttr(1, "style"),
        ],
    );
}

/// An inherited property set on a container reaches its children through the
/// cascade even though no selector names them (`child_cascade`), and a
/// `display: none` toggle on an ancestor keeps the hidden subtree current.
#[test]
fn inheritance_follows_a_restyled_ancestor() {
    let mut s = row(&[&[], &[]]);
    let x = s.add(1, 0, "div", &["b"]);
    s.add(x, 0, "span", &["a"]);
    scenario(
        "inheritance",
        s,
        &[
            Op::ToggleClass(1, "d"),
            Op::ToggleClass(1, "c"),
            Op::ToggleClass(1, "e"),
            Op::ToggleClass(x, "a"),
            Op::ToggleClass(1, "e"),
            // A reset-only change on the parent reaches a child only through
            // an explicit `inherit` (`INHERITS_RESET_STYLE`).
            Op::ToggleClass(x, "j"),
            Op::ToggleClass(1, "i"),
            Op::ToggleClass(1, "i"),
        ],
    );
}

/// A class change whose descendant rule reaches **through** a `display: none`
/// element: rinch styles hidden subtrees, so the invalidation has to walk into
/// one where Stylo's own processor would stop (`EveryDescendant`).
#[test]
fn invalidation_walks_into_a_hidden_subtree() {
    let mut s = row(&[&[]]);
    let w = s.add(1, 0, "div", &["e"]);
    s.add(w, 0, "div", &["b"]);
    scenario(
        "hidden subtree",
        s,
        &[
            // `.k` matches nothing on its own, so the only way to `.b` is the
            // descendant walk — not a re-cascade inherited from above.
            Op::ToggleClass(1, "k"),
            Op::ToggleClass(1, "k"),
            Op::ToggleClass(1, "k"),
            Op::ToggleClass(w, "e"),
        ],
    );
}

/// `[attr=v i]` matches case-insensitively, as in every browser (Selectors 4
/// §6.3; Chrome: `[data-x="y" i]` matches `data-x="Y"`). The twin comparison
/// cannot see this one — both documents would share a wrong matcher — so it is
/// asserted directly.
#[test]
fn the_attribute_case_flag_is_honoured() {
    let mut s = row(&[&[]]);
    s.els
        .get_mut(&1)
        .unwrap()
        .attrs
        .insert("data-x", "Y".into());
    let doc = fresh(&s);
    let n = doc.tree.nodes[doc.tree.body_id].children[0];
    let el = doc.tree.nodes[n].children[0];
    let data = doc.tree.nodes[el].stylo_element_data.borrow();
    let cv = data.as_ref().unwrap().styles.primary.clone().unwrap();
    let fp = style_twin::stylo_fingerprint(&cv);
    assert!(
        fp.contains("--r18=1"),
        "[data-x=\"y\" i] must match data-x=\"Y\":\n{fp}"
    );
}

/// `:focus`, `:active`, `.a:active .b`.
#[test]
fn focus_and_active() {
    let mut s = row(&[&["c"], &["a"]]);
    s.add(2, 0, "span", &["b"]);
    scenario(
        "focus/active",
        s,
        &[
            Op::Focus(Some(1)),
            Op::Active(Some(3)),
            Op::Focus(Some(3)),
            Op::Active(None),
            Op::Focus(None),
        ],
    );
}

/// `:nth-child(2n+1 of .b)` and `:nth-of-type` / `:last-of-type`: a class or
/// tag change on one child moves its siblings' indices.
#[test]
fn nth_of_and_of_type() {
    let mut s = Spec::new();
    for i in 0..5 {
        s.add(0, i, if i % 2 == 0 { "span" } else { "li" }, &["b"]);
    }
    scenario(
        "nth-of",
        s,
        &[
            Op::ToggleClass(1, "b"),
            Op::ToggleClass(3, "b"),
            Op::Insert {
                parent: 0,
                index: 1,
                tag: "span",
                classes: vec!["b"],
            },
            Op::Remove(5),
            Op::Insert {
                parent: 0,
                index: 9,
                tag: "li",
                classes: vec![],
            },
        ],
    );
}
