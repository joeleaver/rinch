//! **A program of its own**, as `registered_font_units_3632_tests` is: it
//! turns `@property` and typed `calc()` arithmetic on, and Stylo's
//! preferences are process-global.
//!
//! - #3695: `lh` and `rlh` against `line-height: normal` read the first
//!   available font's normal line height, the one rinch lays a line out at:
//!   its ascent, descent and line gap, each rounded to whole pixels, as
//!   Chrome and parley's quantized layout round them. The servo build of
//!   Stylo answered 0. A descendant's `rlh` reads the root's line height,
//!   which rinch never handed Stylo: it read a fixed 19.2px.
//! - #3698: only a property's **winning** declaration puts its references in
//!   a cycle with font-size or line-height. An overridden `font-size:
//!   var(--y)` or `line-height: var(--y)` made `--y` invalid when `--y` used
//!   a font-relative unit, and line-height's references were in font-size's
//!   cycle as well, so `--y: 1em; line-height: var(--y)` was invalid too.
//!
//! The face, the harness and the Chrome version are
//! `registered_font_units_3632_tests`'s. Expected values are Chrome 159's
//! `getBoundingClientRect` widths and heights, with the faces loaded through
//! `@font-face`.

#[path = "support/registered_font_units.rs"]
#[allow(dead_code)] // The harness serves three programs; this one uses part of it.
mod support;

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;
use support::*;

/// `.lowlh`, a line-height declaration of lower precedence than the block's
/// own style (`support`'s `.lowfs` is the font-size one).
const LOW_LINE_HEIGHT: &str = ".lowlh { line-height: var(--y); }";

/// `.rl` and `.rlfix`: a `font-size: var(--y)` in a lower layer, under a
/// winner whose fallback (`--z` is never declared) is `revert-layer` or a
/// length.
const LAYERS: &str = "@layer base { .rl, .rlfix { font-size: var(--y); } } \
    @layer top { .rl { font-size: var(--z, revert-layer); } \
    .rlfix { font-size: var(--z, 30px); } }";

/// A case: its name, the root's style, the parent's, the block's custom
/// property declarations and the rest of its own style, its class, and
/// Chrome's width and height of the block.
struct Case<'a> {
    name: &'a str,
    root: &'a str,
    parent: &'a str,
    vars: &'a str,
    own: &'a str,
    class: Option<&'a str>,
    chrome: (f32, f32),
}

/// A block's used width and height: what its `width` and `height` computed
/// to (each case gives both a length).
fn size(d: &RinchDocument, b: NodeId) -> (f32, f32) {
    let style = &d.tree.get(b.0).unwrap().computed_style;
    let px = |v: &DimensionValue| match v {
        DimensionValue::Length(px) => *px,
        other => panic!("computed to {other:?}"),
    };
    (px(&style.width), px(&style.height))
}

/// Runs each case with the block's custom properties declared before the
/// rest of its style and after it (Stylo visits custom properties in the
/// reverse of their declaration order).
fn check(cases: &[Case]) {
    let _prefs = PREFS.lock().unwrap_or_else(|e| e.into_inner());
    let mut wrong = Vec::new();
    for case in cases {
        for vars_first in [true, false] {
            let mut d = doc();
            d.load_css(LOW_LINE_HEIGHT);
            d.load_css(LAYERS);
            let html = NodeId(d.tree.html_id);
            d.set_attribute(html, "style", case.root);
            let body = d.body();
            let p = div(&mut d, body, case.parent);
            let style = if vars_first {
                format!("{}; {}", case.vars, case.own)
            } else {
                format!("{}; {}", case.own, case.vars)
            };
            let b = div(&mut d, p, &style);
            if let Some(class) = case.class {
                d.set_attribute(b, "class", class);
            }
            d.resolve_layout(800.0, 600.0);
            let got = size(&d, b);
            let near = |g: f32, c: f32| (g - c).abs() <= 0.02;
            if !(near(got.0, case.chrome.0) && near(got.1, case.chrome.1)) {
                wrong.push(format!(
                    "{} (custom properties {}): (width, height) got {got:?}, Chrome 159 {:?}",
                    case.name,
                    if vars_first { "first" } else { "last" },
                    case.chrome,
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const INTER_20: &str = "font-family: InterT; font-size: 20px";
const INTER_13: &str = "font-family: InterT; font-size: 13px";
const AXIS_30: &str = "font-family: AxisFace; font-size: 30px";

/// #3695: `lh` against `line-height: normal` is the first available font's
/// ascent + descent + line gap, each rounded to whole pixels. Chrome 159:
///
/// | font | ascent, descent, gap | `lh` |
/// |---|---|---|
/// | axis face, 20px | 16, 4, 0 | 20px |
/// | axis face, 30px (`opsz` 30 moves the ascent to 834 units: 25.02px) | 25, 6, 0 | 31px |
/// | Inter, 20px (1984 and 494 of 2048 units) | 19.375, 4.82, 0 | 24px |
/// | Inter, 13px | 12.59, 3.14, 0 | 16px |
///
/// Unrounded, Inter would give 24.2px and 15.73px. The old servo build gave
/// 0 in every case. A line of text in the same font is as tall (Chrome: 20,
/// 31, 24 and 16px), here and in rinch.
#[test]
fn lh_reads_the_normal_line_height() {
    check(&[
        Case {
            name: "2lh in a registered property, axis face 20px",
            root: "",
            parent: AXIS_20,
            vars: "--y: 2lh",
            own: "width: 2lh; height: var(--y)",
            class: None,
            chrome: (40.0, 40.0),
        },
        Case {
            name: "the block's own font-size, axis face 30px",
            root: "",
            parent: AXIS_20,
            vars: "--y: 1lh",
            own: "font-size: 30px; width: 2lh; height: var(--y)",
            class: None,
            chrome: (62.0, 31.0),
        },
        Case {
            name: "Inter 20px",
            root: "",
            parent: INTER_20,
            vars: "--y: 1lh",
            own: "width: 10lh; height: var(--y)",
            class: None,
            chrome: (240.0, 24.0),
        },
        Case {
            name: "Inter 13px",
            root: "",
            parent: INTER_13,
            vars: "--y: 1lh",
            own: "width: 100lh; height: var(--y)",
            class: None,
            chrome: (1600.0, 16.0),
        },
    ]);
}

/// A line of text at `line-height: normal` is as tall as `1lh` in its font:
/// the unit reads the line height rinch lays the line out at, under a
/// `font-size-adjust` too (#3700; `lh_follows_font_size_adjust`).
#[test]
fn lh_is_the_height_of_a_normal_line() {
    let _prefs = PREFS.lock().unwrap_or_else(|e| e.into_inner());
    for (font, chrome) in [
        (AXIS_20, 20.0),
        (AXIS_30, 31.0),
        (INTER_20, 24.0),
        (INTER_13, 16.0),
        (&*format!("{INTER_20}; font-size-adjust: 0.6"), 26.0),
        (&*format!("{INTER_13}; font-size-adjust: 0.6"), 17.0),
    ] {
        let mut d = doc();
        let body = d.body();
        let line = div(&mut d, body, &format!("{font}; height: auto"));
        let text = d.create_text("x");
        d.append_child(line, text);
        let unit = div(&mut d, body, &format!("{font}; width: 1lh"));
        d.resolve_layout(800.0, 600.0);
        let height = d.tree.get(line.0).unwrap().layout.height;
        let (lh, _) = size(&d, unit);
        assert!(
            (height - chrome).abs() <= 0.02 && (lh - chrome).abs() <= 0.02,
            "{font}: line {height}, 1lh {lh}, Chrome 159 {chrome}"
        );
    }
}

/// #3695: a descendant's `rlh` reads the root's line height, `normal`
/// included; rinch handed Stylo no root line height, so it read 19.2px
/// (16px × 1.2) whatever the root's. Chrome 159, the root's `line-height`
/// `normal` unless noted: axis face 20px 20px, axis face 30px 31px, Inter
/// 13px 16px, axis face 20px at `line-height: 1.5` 30px. (The root's own
/// `rlh` is left out: Chrome 159 resolves it against the root's previous
/// style.)
#[test]
fn rlh_reads_the_roots_line_height() {
    check(&[
        Case {
            name: "root axis face 20px",
            root: AXIS_20,
            parent: "height: auto",
            vars: "--y: 2rlh",
            own: "font-size: 40px; width: 10rlh; height: var(--y)",
            class: None,
            chrome: (200.0, 40.0),
        },
        Case {
            name: "root axis face 30px",
            root: AXIS_30,
            parent: "height: auto",
            vars: "--y: 1rlh",
            own: "font-size: 10px; width: 10rlh; height: var(--y)",
            class: None,
            chrome: (310.0, 31.0),
        },
        Case {
            name: "root Inter 13px",
            root: INTER_13,
            parent: "height: auto",
            vars: "--y: 1rlh",
            own: "width: 100rlh; height: var(--y)",
            class: None,
            chrome: (1600.0, 16.0),
        },
        Case {
            name: "root line-height 1.5",
            root: "font-family: AxisFace; font-size: 20px; line-height: 1.5",
            parent: "height: auto",
            vars: "--y: 1rlh",
            own: "width: 10rlh; height: var(--y)",
            class: None,
            chrome: (300.0, 30.0),
        },
    ]);
}

/// The parent of #3698's cases: the axis face at 20px, `line-height: 30px`.
const LH_30: &str = "font-family: AxisFace; font-size: 20px; line-height: 30px";

/// #3698: an overridden `font-size: var(--y)` or `line-height: var(--y)` puts
/// `--y` in no cycle; only the winning declaration's references are cycle
/// edges. And line-height's references are not in font-size's cycle: `--y:
/// 1em; line-height: var(--y)` is `--y` at the element's font-size. Chrome
/// 159 gives each block's `--y` (its height):
///
/// | block | `--y` |
/// |---|---|
/// | `.lowfs`, `font-size: 40px; --y: 1ex` (axis face at 20px) | 24px |
/// | `.lowfs`, `font-size: 40px; --y: 1em` | 40px |
/// | `.lowfs`, `font-size: 40px; --y: 1lh` | 30px |
/// | `.lowfs`, `font-size: 30px; --y: 2lh`, `line-height: normal` (#3695 too) | 62px |
/// | `.lowlh`, `font-size: 40px; line-height: 50px; --y: 2lh` | 100px |
/// | `.lowlh`, `font-size: 40px; line-height: 50px; --y: 2em` | 80px |
/// | `font-size: 40px; --y: 1em; line-height: var(--y)` | 40px |
/// | `font-size: 40px; --y: 1ex; line-height: var(--y)` | 24px |
///
/// The fork gave `--y` its initial value, 0, in each. The real cycles are
/// kept: `--y: 1lh; line-height: var(--y)` and `--y: 1lh; font-size:
/// var(--y)` give 0 in Chrome and here.
#[test]
fn only_the_winning_declaration_is_in_the_cycle() {
    let case = |name, parent, vars, own, class, y| Case {
        name,
        root: "",
        parent,
        vars,
        own,
        class,
        chrome: (10.0, y),
    };
    check(&[
        case(
            "overridden font-size, ex",
            AXIS_20,
            "--y: 1ex",
            "width: 10px; font-size: 40px; height: var(--y)",
            Some("lowfs"),
            24.0,
        ),
        case(
            "overridden font-size, em",
            LH_30,
            "--y: 1em",
            "width: 10px; font-size: 40px; height: var(--y)",
            Some("lowfs"),
            40.0,
        ),
        case(
            "overridden font-size, lh",
            LH_30,
            "--y: 1lh",
            "width: 10px; font-size: 40px; height: var(--y)",
            Some("lowfs"),
            30.0,
        ),
        case(
            "overridden font-size, lh against normal",
            AXIS_20,
            "--y: 2lh",
            "width: 10px; font-size: 30px; height: var(--y)",
            Some("lowfs"),
            62.0,
        ),
        case(
            "overridden line-height, lh",
            LH_30,
            "--y: 2lh",
            "width: 10px; font-size: 40px; line-height: 50px; height: var(--y)",
            Some("lowlh"),
            100.0,
        ),
        case(
            "overridden line-height, em",
            LH_30,
            "--y: 2em",
            "width: 10px; font-size: 40px; line-height: 50px; height: var(--y)",
            Some("lowlh"),
            80.0,
        ),
        case(
            "line-height in em",
            LH_30,
            "--y: 1em",
            "width: 10px; font-size: 40px; line-height: var(--y); height: var(--y)",
            None,
            40.0,
        ),
        case(
            "line-height in ex",
            LH_30,
            "--y: 1ex",
            "width: 10px; font-size: 40px; line-height: var(--y); height: var(--y)",
            None,
            24.0,
        ),
        case(
            "line-height's cycle",
            LH_30,
            "--y: 1lh",
            "width: 10px; font-size: 40px; line-height: var(--y); height: var(--y)",
            None,
            0.0,
        ),
        case(
            "font-size's cycle",
            LH_30,
            "--y: 1lh",
            "width: 10px; font-size: var(--y); height: var(--y)",
            None,
            0.0,
        ),
    ]);
}

/// #3698: a winner with a fallback decides alone unless the fallback may be
/// a revert keyword. Chrome 159, the axis face at 20px:
///
/// | block | `--y` |
/// |---|---|
/// | `.lowfs`, `font-size: var(--z, 40px); --y: 1em` | 40px |
/// | `.rlfix` (`var(--z, 30px)` over a lower layer's `var(--y)`), `--y: 2em` | 60px |
/// | `.rl` (`var(--z, revert-layer)` over the same), `--y: 2em` | 0 |
///
/// The last reverts to the lower layer's `font-size: var(--y)`, a cycle.
#[test]
fn a_winning_fallback_decides_alone_unless_it_may_revert() {
    let case = |name, vars, own, class, y| Case {
        name,
        root: "",
        parent: AXIS_20,
        vars,
        own,
        class: Some(class),
        chrome: (10.0, y),
    };
    check(&[
        case(
            "a length fallback",
            "--y: 1em",
            "width: 10px; font-size: var(--z, 40px); height: var(--y)",
            "lowfs",
            40.0,
        ),
        case(
            "a length fallback over a layer",
            "--y: 2em",
            "width: 10px; height: var(--y)",
            "rlfix",
            60.0,
        ),
        case(
            "a revert-layer fallback",
            "--y: 2em",
            "width: 10px; height: var(--y)",
            "rl",
            0.0,
        ),
    ]);
}

/// #3695: a change of the root's line height reaches a descendant's `rlh`
/// that has already read it. Chrome 159, a child's `10rlh` under a root of
/// the axis face at 20px: 200px; at `line-height: 30px` 300px; then at 30px
/// with `line-height: normal`, 310px.
#[test]
fn rlh_follows_a_change_of_the_roots_line_height() {
    let _prefs = PREFS.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = doc();
    let html = NodeId(d.tree.html_id);
    let body = d.body();
    let b = div(&mut d, body, "width: 10rlh; height: 10px");
    let mut got = Vec::new();
    for root in [
        AXIS_20,
        "font-family: AxisFace; font-size: 20px; line-height: 30px",
        AXIS_30,
    ] {
        d.set_attribute(html, "style", root);
        d.resolve_layout(800.0, 600.0);
        got.push(size(&d, b).0);
    }
    assert_eq!(got, [200.0, 300.0, 310.0], "10rlh after each root style");
}

/// `lh` under a `font-size-adjust` reads the face at the used size the
/// adjustment gives (#3687), as Chrome 159's line is laid out: Inter's `0.6`
/// makes 20px 21.97px, whose normal line is 21 + 5 = 26px (a line of text is
/// 26px high there too), and 13px 14.28px, 14 + 3 = 17px.
#[test]
fn lh_follows_font_size_adjust() {
    let case = |name, parent, own, chrome| Case {
        name,
        root: "",
        parent,
        vars: "--y: 1lh",
        own,
        class: None,
        chrome,
    };
    check(&[
        case(
            "Inter 20px, 0.6",
            INTER_20,
            "font-size-adjust: 0.6; width: 1lh; height: var(--y)",
            (26.0, 26.0),
        ),
        case(
            "Inter 13px, 0.6",
            INTER_13,
            "font-size-adjust: 0.6; width: 100lh; height: var(--y)",
            (1700.0, 17.0),
        ),
    ]);
}
