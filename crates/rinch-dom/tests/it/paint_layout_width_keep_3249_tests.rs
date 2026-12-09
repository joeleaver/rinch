//! A soft-wrapped paint layout kept across a width change is the one a fresh
//! build makes (#3249, the follow-up of #3243).
//!
//! `ifc::width_keep` keeps a wrapped paragraph's layout when the new width
//! lies inside the range parley's breaker reports its decisions hold over
//! (`parley::Layout::break_fit_range`). These tests sweep many widths and
//! moves, small and large, under each style that changes where a line may
//! break or what of it hangs, and assert that every line's text, break,
//! offset, indent, advance, hanging white space and baseline are a fresh
//! document's at the new width, kept or not. They also assert the sweep
//! covers both outcomes: moves the keep takes, and moves whose lines differ,
//! where a keep that took them would be wrong.

use super::paint_layout_width_keep_3243_tests::{doc_with, el, lines, stretched};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::perf::Counter::ShapeIfcBuild;

const VP: (f32, f32) = (400.0, 300.0);

/// A block `.r` whose content is `html`, stretched to a parent `w` px wide.
fn stretched_html(css: &str, html: &str, w: f32) -> (RinchDocument, NodeId, NodeId) {
    let mut doc = doc_with(css);
    let body = doc.body();
    let parent = el(&mut doc, body, "div", "");
    doc.set_attribute(parent, "style", &format!("width: {w}px"));
    let root = el(&mut doc, parent, "div", "r");
    doc.set_inner_html(root, html);
    doc.resolve_layout(VP.0, VP.1);
    doc.resolve_layout(VP.0, VP.1);
    (doc, parent, root)
}

/// One style: the root's CSS and its content, as text or as HTML.
struct Case {
    css: &'static str,
    text: &'static str,
    html: bool,
}

const fn text(css: &'static str, text: &'static str) -> Case {
    Case {
        css,
        text,
        html: false,
    }
}

const fn html(css: &'static str, text: &'static str) -> Case {
    Case {
        css,
        text,
        html: true,
    }
}

const PARAGRAPH: &str = "The quick brown fox jumps over the lazy dog, and then \
     it jumps over the lazy dog once more before it rests";

const CASES: &[Case] = &[
    text("", PARAGRAPH),
    text(".r { text-indent: 23.5px }", PARAGRAPH),
    text(".r { text-indent: -20px; padding-left: 20px }", PARAGRAPH),
    text(".r { text-indent: 30px hanging }", PARAGRAPH),
    text(".r { letter-spacing: 1.5px }", PARAGRAPH),
    text(".r { word-spacing: 6px }", PARAGRAPH),
    text(
        "",
        "extra\u{ad}ordinarily hyphen\u{ad}ated words wrap at their \
         soft\u{ad}hyphens when\u{ad}ever they must",
    ),
    text(
        "",
        "office fiery affinity -> ffi flow => fluffier ligatures -> \
         official fifty",
    ),
    text(
        ".r { white-space: pre-wrap }",
        "Spaces  that   hang    at the     ends of     lines      \
         and    words     between",
    ),
    text(
        ".r { white-space: break-spaces }",
        "Spaces  that   break    at the     ends of     lines      ",
    ),
    text(
        ".r { white-space: pre-line }",
        "Forced breaks\nbetween lines that also wrap at the width\n",
    ),
    text(
        ".r { overflow-wrap: anywhere }",
        "a Pneumonoultramicroscopicsilicovolcanoconiosis word longer than its box",
    ),
    text(
        ".r { word-break: break-all }",
        "every letter is a place this paragraph may break its lines",
    ),
    text(
        "",
        "no\u{a0}break\u{a0}\u{a0}runs keep\u{a0}words together\u{a0}here \
         and\u{a0}there as the lines wrap",
    ),
    text(".r { text-align: justify }", PARAGRAPH),
    text(
        ".r { white-space: pre-wrap; tab-size: 5 }",
        "tabs\tbetween\twords move\tto their\tstops as the\tlines wrap\tagain",
    ),
    text(".r { text-align: right }", PARAGRAPH),
    html(
        ".ib { display: inline-block; width: 37.3px; height: 10px }",
        "boxes <span class=\"ib\"></span> between words<span class=\"ib\"></span>and \
         glued to <span class=\"ib\"></span> text at the line ends",
    ),
    html(
        ".pad { padding: 0 6px; border-right: 2px solid }",
        "an inline <span class=\"pad\">element with padding</span> whose \
         edges <span class=\"pad\">may meet</span> a line end",
    ),
];

/// The widths each case is laid out at first.
fn starts() -> impl Iterator<Item = f32> {
    (0..24).map(|i| 96.0 + 7.37 * i as f32)
}

/// How far each start moves: fractions of a pixel, across a rounding
/// boundary, and whole pixels, both ways.
const MOVES: [f32; 8] = [0.03, -0.07, 0.31, -0.45, 0.93, -1.6, 4.2, -9.8];

/// Lay `case` out at `w1`, move its container to `w2` (the root's content
/// and style are untouched), and compare with a document built at `w2`.
/// Returns whether the move built the root again, or the mismatch.
fn move_and_compare(case: &Case, w1: f32, w2: f32) -> Result<bool, String> {
    let build = |w| {
        if case.html {
            stretched_html(case.css, case.text, w)
        } else {
            stretched(case.css, case.text, w)
        }
    };
    let (mut doc, parent, root) = build(w1);
    let before = lines(&doc, root);
    doc.tree.perf.reset();
    doc.set_attribute(parent, "style", &format!("width: {w2}px"));
    doc.resolve_layout(VP.0, VP.1);
    let built = doc.tree.perf.end_frame().get(ShapeIfcBuild) > 0;
    let (fresh, _, fresh_root) = build(w2);
    let (moved, fresh) = (lines(&doc, root), lines(&fresh, fresh_root));
    if moved != fresh {
        return Err(format!(
            "lines differ (built again: {built}; the lines at {w1} were {}):\n  \
             moved {moved:#?}\n  fresh {fresh:#?}",
            if before == fresh {
                "the fresh ones"
            } else {
                "others"
            },
        ));
    }
    Ok(built)
}

/// Every case, at every start, moved by every move: the lines are a fresh
/// build's. Every move runs before the test fails, and the failure lists
/// them all. The sweep keeps some wrapped layouts, and covers moves that
/// change some lines, where a kept layout would be wrong.
#[test]
fn a_kept_wrapped_layout_is_a_fresh_builds() {
    let mut failures = Vec::new();
    let (mut kept_wrapped, mut changed) = (0usize, 0usize);
    let mut runs = 0usize;
    for case in CASES {
        for w1 in starts() {
            for d in MOVES {
                let w2 = w1 + d;
                runs += 1;
                let name = format!("{:?} {:?} {w1} -> {w2}", case.css, case.text);
                match move_and_compare(case, w1, w2) {
                    Ok(built) => {
                        let at = |w| {
                            if case.html {
                                let (doc, _, root) = stretched_html(case.css, case.text, w);
                                lines(&doc, root)
                            } else {
                                let (doc, _, root) = stretched(case.css, case.text, w);
                                lines(&doc, root)
                            }
                        };
                        let (l1, l2) = (at(w1), at(w2));
                        if l1 != l2 {
                            changed += 1;
                        } else if !built && l1.iter().any(|l| l.contains(" Regular ")) {
                            kept_wrapped += 1;
                        }
                    }
                    Err(e) => failures.push(format!("{name}: {e}")),
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {runs} moves failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
    // The keep fires for wrapped text, and the sweep reaches moves whose
    // lines change, so a keep that took those would fail above.
    assert!(
        kept_wrapped > runs / 4,
        "only {kept_wrapped} of {runs} moves kept a soft-wrapped layout"
    );
    assert!(
        changed > runs / 10,
        "only {changed} of {runs} moves changed the lines"
    );
}

/// The keep itself, on the plain paragraph: a fractional move that leaves
/// every line's break where it was builds nothing, and one past the range
/// (a whole line's last word no longer fitting) builds the root again.
#[test]
fn a_wrapped_paragraph_is_kept_until_a_break_moves() {
    let case = &CASES[0];
    let at = |w: f32| {
        let (doc, _, root) = stretched(case.css, case.text, w);
        lines(&doc, root)
    };
    // A start whose lines hold 8px either way, wider than any glyph: parley
    // ends the range at the first glyph that overflowed, not at the word.
    let w1 = starts()
        .find(|&w| at(w - 8.0) == at(w) && at(w + 8.0) == at(w))
        .expect("some start's lines hold 8px either way");
    assert!(
        at(w1).len() > 2,
        "premise: the paragraph wraps at {w1}: {:?}",
        at(w1)
    );
    assert_eq!(move_and_compare(case, w1, w1 + 0.1), Ok(false));
    assert_eq!(move_and_compare(case, w1, w1 - 0.1), Ok(false));
    // The nearest narrower width whose lines differ is built again.
    let narrower = (1..400)
        .map(|i| w1 - 0.05 * i as f32)
        .find(|&w| at(w) != at(w1))
        .expect("a narrower width breaks differently");
    assert_eq!(move_and_compare(case, w1, narrower), Ok(true));
}

/// Paragraphs rinch breaks again after parley (`hang_pass`): an edge box at
/// a line's end, and `pre` spaces beside wrapping ones. parley's range does
/// not cover what that pass decides, so they take no keep; swept densely,
/// since the widths where a keep would go wrong are a few fractions of a
/// pixel wide.
#[test]
fn a_paragraph_rinch_breaks_again_is_built_again() {
    const AGAIN: &[Case] = &[
        html(
            ".pad { padding-right: 14px }",
            "aaaa <span class=\"pad\">bbbb</span> cc <span class=\"pad\">dddd</span> eee \
             <span class=\"pad\">ff</span> ggggg <span class=\"pad\">hhh</span> iii jj \
             <span class=\"pad\">kkkk</span> l <span class=\"pad\">mmmmm</span> nn",
        ),
        html(
            ".pre { white-space: pre }",
            "words <span class=\"pre\">   </span>next <span class=\"pre\">  x  </span> and \
             more words <span class=\"pre\"> </span>here and <span class=\"pre\">  </span>there \
             as <span class=\"pre\">    </span>the lines wrap",
        ),
    ];
    let mut failures = Vec::new();
    let mut runs = 0usize;
    for case in AGAIN {
        for i in 0..90 {
            let w1 = 40.0 + 1.73 * i as f32;
            for d in [0.05, -0.05, 0.2, -0.2, 0.6, -0.6, 1.5, -1.5] {
                runs += 1;
                if let Err(e) = move_and_compare(case, w1, w1 + d) {
                    failures.push(format!("{:?} {w1} -> {}: {e}", case.css, w1 + d));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {runs} moves failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
