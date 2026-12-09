//! A paint layout kept across a width change is the one a fresh build makes,
//! for the styles that read the width in their own ways (#3243).
//!
//! `paint_layout_width_keep_3243_tests` pins the keep on moves inside one
//! rounded box. These cases move the container by any amount, rounded box
//! included, under each style whose lines or their placement could follow
//! the width: indents, preserved and breaking spaces, letter and word
//! spacing, justification, bidi text, aligned text that may not wrap and
//! no-break spaces. Each lays a root out at one width, moves its container
//! to another, and asserts that every line's text, offset, advance and
//! baseline are a fresh document's at the second width, and whether the move
//! kept the layout or built it again (`shape_ifc_build`).

use super::paint_layout_width_keep_3243_tests::{lines, stretched};
use rinch_core::dom::DomContent;
use rinch_dom::perf::Counter::ShapeIfcBuild;

const VP: (f32, f32) = (400.0, 300.0);

/// The width moves, from the first width to the second: a large shrink and
/// a large growth, and two fractional moves across a rounding boundary.
const MOVES: [(f32, f32); 4] = [
    (300.3, 220.6),
    (180.0, 360.0),
    (250.25, 250.75),
    (321.4, 321.6),
];

/// A sentence that wraps at the narrower widths and fits the wider ones.
const SENTENCE: &str = "Keep these lines where a fresh build puts them";

/// One style: the root's CSS, its text, and how many paint layouts each of
/// [`MOVES`] builds (0: kept, 1: built again).
struct Case {
    css: &'static str,
    text: &'static str,
    built: [u64; 4],
}

const CASES: &[Case] = &[
    Case {
        css: ".r { text-indent: -20px; padding-left: 20px }",
        text: SENTENCE,
        built: [1, 1, 0, 0],
    },
    Case {
        css: ".r { text-indent: 30px }",
        text: SENTENCE,
        built: [1, 1, 0, 0],
    },
    Case {
        css: ".r { white-space: pre-line; text-indent: 30px each-line }",
        text: "First line of text\nSecond line, after a forced break",
        built: [1, 1, 0, 0],
    },
    Case {
        css: ".r { text-indent: 30px hanging }",
        text: SENTENCE,
        built: [1, 1, 0, 0],
    },
    Case {
        css: ".r { white-space: pre-wrap }",
        text: "Trailing spaces   \nstay at the end of a line      ",
        built: [0, 0, 0, 0],
    },
    Case {
        css: ".r { white-space: break-spaces }",
        text: "Spaces    that    break     between words   ",
        built: [1, 1, 0, 0],
    },
    Case {
        css: ".r { letter-spacing: 1.5px }",
        text: SENTENCE,
        built: [1, 1, 0, 0],
    },
    Case {
        css: ".r { word-spacing: 6px }",
        text: SENTENCE,
        built: [1, 1, 0, 0],
    },
    Case {
        css: ".r { text-align: justify }",
        text: SENTENCE,
        built: [1, 1, 1, 0],
    },
    Case {
        css: ".r { direction: ltr }",
        text: "Shalom שלום עולם",
        built: [0, 0, 0, 0],
    },
    Case {
        css: ".r { unicode-bidi: plaintext }",
        text: "שלום עולם, hello",
        built: [1, 1, 1, 1],
    },
    Case {
        css: ".r { white-space: nowrap; text-align: right }",
        text: "Item 12, aligned right",
        built: [1, 1, 1, 1],
    },
    Case {
        css: ".r { white-space: nowrap; text-align: center }",
        text: "Item 12, centred",
        built: [1, 1, 1, 1],
    },
    Case {
        css: ".r { white-space: pre; direction: rtl }",
        text: "line one\nthe second line",
        built: [1, 1, 1, 1],
    },
    Case {
        css: "",
        text: "no\u{a0}break\u{a0}\u{a0}\u{a0}runs keep\u{a0}\u{a0}words together\u{a0}here",
        built: [1, 1, 0, 0],
    },
];

/// Lay `.r` out at `w1`, move its container to `w2` (the root's text and
/// style are untouched), and compare its lines with a document built at
/// `w2`. Returns how many paint layouts the move built, or the mismatch.
fn move_any(case: &Case, w1: f32, w2: f32) -> Result<u64, String> {
    let (mut doc, parent, root) = stretched(case.css, case.text, w1);
    doc.tree.perf.reset();
    doc.set_attribute(parent, "style", &format!("width: {w2}px"));
    doc.resolve_layout(VP.0, VP.1);
    let built = doc.tree.perf.end_frame().get(ShapeIfcBuild);
    let (fresh, _, fresh_root) = stretched(case.css, case.text, w2);
    let (moved, fresh) = (lines(&doc, root), lines(&fresh, fresh_root));
    if moved != fresh {
        return Err(format!(
            "lines differ (built {built}):\n  moved {moved:#?}\n  fresh {fresh:#?}"
        ));
    }
    Ok(built)
}

/// Every style, moved each way of [`MOVES`]: the lines are a fresh build's,
/// and the layout is kept or built again as pinned. Every case runs before
/// the test fails, and the failure lists them all.
#[test]
fn a_width_change_under_each_style_gives_a_fresh_builds_lines() {
    let mut failures = Vec::new();
    for case in CASES {
        for (&(w1, w2), &want) in MOVES.iter().zip(&case.built) {
            let name = format!("{:?} {:?} {w1} -> {w2}", case.css, case.text);
            match move_any(case, w1, w2) {
                Ok(built) if built == want => {}
                Ok(built) => failures.push(format!("{name}: built {built}, want {want}")),
                Err(e) => failures.push(format!("{name}: {e}")),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases failed:\n{}",
        failures.len(),
        CASES.len() * MOVES.len(),
        failures.join("\n")
    );
}

/// The premise of the table: the moves cover both outcomes, and some lines
/// wrap at one width and not the other, so a kept layout would be wrong.
#[test]
fn the_width_moves_both_keep_and_rebuild() {
    let built: Vec<u64> = CASES.iter().flat_map(|c| c.built).collect();
    assert!(built.contains(&0) && built.contains(&1), "{built:?}");
    let count = |w: f32| {
        let (doc, _, root) = stretched("", SENTENCE, w);
        lines(&doc, root).len()
    };
    assert!(
        count(180.0) > count(360.0),
        "premise: the sentence wraps at 180 only"
    );
}
