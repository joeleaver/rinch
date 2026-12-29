//! A box sized from its own text holds that text: no "…" and no second line
//! (#3922).
//!
//! Such a box is as wide as its text plus its padding and border, summed with
//! its siblings and gaps, and paint breaks and cuts its lines at what is left
//! when those are taken off again (#3202). In `f32` that is a step or two
//! below the text's own width for about one label in seven, so `Play` in a
//! button was drawn `Pl…` and `Save as` on two lines, in boxes made for them.
//! `ifc::fit_noise` allows for those steps. It is far below 1/64px, the least
//! overflow Chrome's layout units can hold, so a box that much too narrow
//! still cuts and still wraps.
//!
//! Also here, over the same labels: a float after the text (#3925) and a
//! `text-indent` (#3924) in such a box, and in one a little narrower.
//!
//! Set in the bundled Inter under an override name, so the widths, and with
//! them which labels lose a step, are this face's and not the host's.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const FACE: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const CSS: &str = "
    body { margin: 0; font-family: ProbeFace; line-height: 20px; }
    .label { overflow: hidden; text-overflow: ellipsis; }
    .btn { display: inline-flex; align-items: center; justify-content: center; gap: 8px;
           height: 24px; padding: 0 10px; max-width: 100%; border: 1px solid red; }
    .icon { flex: none; width: 15px; height: 15px; }
";
/// The least overflow Chrome's layout units can hold.
const CHROME_UNIT: f32 = 1.0 / 64.0;

const LABELS: &[&str] = &[
    "Play",
    "Stop",
    "Save",
    "Cancel",
    "OK",
    "Import",
    "Settings",
    "Undo",
    "Publish",
    "Play now",
    "Save as",
    "Delete all items",
];
const FONT_SIZES: &[f32] = &[11.0, 12.0, 12.35, 13.0, 13.3, 14.4, 16.0, 17.6];
const SPACINGS: &[&str] = &["normal", "0.02em", "0.3px", "-0.1px"];

/// Boxes sized from the label in them: `(name, the row's style, the
/// button's class and style, the label's style, whether an icon sits beside
/// it)`.
const BOXES: &[(&str, &str, &str, &str, &str, bool)] = &[
    ("inline-block", "", "", "", "display: inline-block", false),
    (
        "padded inline-block",
        "",
        "",
        "",
        "display: inline-block; padding: 0 0.7em; border: 1px solid",
        false,
    ),
    ("flex item", "", "", "display: flex", "min-width: 0", false),
    ("button", "", "btn", "", "min-width: 0", true),
    (
        "button in a flex row",
        "display: flex; padding: 0 3.3px",
        "btn",
        "",
        "min-width: 0",
        true,
    ),
    (
        "block label in an inline-block",
        "",
        "",
        "display: inline-block; padding: 0 9.6px; border: 1px solid",
        "display: block",
        false,
    ),
    (
        "absolute button at a fraction",
        "position: relative; height: 40px",
        "btn",
        "position: absolute; left: 33.37px",
        "min-width: 0",
        true,
    ),
    (
        "padded max-content",
        "",
        "",
        "",
        "display: block; width: max-content; padding: 0 3.3px",
        false,
    ),
    (
        "fit-content",
        "",
        "",
        "",
        "display: block; width: fit-content; padding: 0 3.3px",
        false,
    ),
    (
        "padded float",
        "",
        "",
        "",
        "float: left; padding: 0 3.3px",
        false,
    ),
    (
        "auto grid track",
        "",
        "",
        "display: inline-grid; grid-template-columns: auto auto; gap: 3px",
        "min-width: 0",
        true,
    ),
    // The largest number on the way sets the step: here over 1024px.
    (
        "button padded to 1400px",
        "width: 1600px",
        "",
        "display: inline-flex; padding: 0 611.1px 0 713.3px; gap: 0.1em",
        "min-width: 0",
        true,
    ),
];

fn doc() -> RinchDocument {
    use parley::fontique::{Blob, FontInfoOverride};
    let mut doc = RinchDocument::new();
    let registered = doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(FACE)),
        Some(FontInfoOverride {
            family_name: Some("ProbeFace"),
            ..Default::default()
        }),
    );
    assert_eq!(registered.len(), 1, "one file, one family");
    doc.load_css(CSS);
    doc
}

fn element(d: &mut RinchDocument, parent: NodeId, class: &str, style: &str) -> NodeId {
    let e = d.create_element("div");
    d.set_attribute(e, "class", class);
    d.set_attribute(e, "style", style);
    d.append_child(parent, e);
    e
}

fn text(d: &mut RinchDocument, parent: NodeId, text: &str) -> NodeId {
    let t = d.create_text(text);
    d.append_child(parent, t);
    t
}

/// What paint made of the lines `text` is on.
#[derive(Debug)]
struct Painted {
    lines: usize,
    /// The lines as drawn, when one is cut.
    cut: Option<Vec<String>>,
    /// How far the widest line passes the width the box has for it.
    past: f32,
    /// The height of the box the lines are in.
    height: f32,
}

fn painted(d: &RinchDocument, text: NodeId) -> Painted {
    let root = d.tree.get(text.0).unwrap().ifc_root.expect("an IFC root");
    let node = d.tree.get(root).unwrap();
    let il = node.text_layout.as_ref().expect("laid out");
    Painted {
        lines: il.layout.lines().count(),
        cut: il.painted_lines(),
        past: il.layout.width() - il.max_width,
        height: node.layout.height,
    }
}

/// Every label in every box, under `white-space: {white_space}`: how many
/// boxes came out narrower than their text, and what was wrong with any.
fn sweep(white_space: &str) -> (usize, Vec<String>) {
    let (mut narrower, mut wrong) = (0, Vec::new());
    for &(name, row_style, class, button_style, label_style, icon) in BOXES {
        let mut d = doc();
        let body = d.body();
        let mut texts = Vec::new();
        for size in FONT_SIZES {
            for spacing in SPACINGS {
                for label in LABELS {
                    let row = element(
                        &mut d,
                        body,
                        "",
                        &format!(
                            "width: 400px; {row_style}; font-size: {size}px; \
                             letter-spacing: {spacing}; white-space: {white_space}"
                        ),
                    );
                    let button = element(&mut d, row, class, button_style);
                    if icon {
                        element(&mut d, button, "icon", "");
                    }
                    let holder = element(&mut d, button, "label", label_style);
                    let t = text(&mut d, holder, label);
                    texts.push((t, format!("{name}: `{label}` {size}px, spacing {spacing}")));
                }
            }
        }
        d.resolve_layout(1800.0, 600.0);
        for (t, what) in texts {
            let p = painted(&d, t);
            narrower += usize::from(p.past > 0.0);
            // One line of 20px, and at most 2px of border.
            if p.cut.is_some() || p.lines != 1 || p.height > 24.0 {
                wrong.push(format!("{what}: {p:?}"));
            }
        }
    }
    (narrower, wrong)
}

fn assert_labels_whole(white_space: &str) {
    let (narrower, wrong) = sweep(white_space);
    assert!(
        wrong.is_empty(),
        "{} labels cut or wrapped in a box sized from them:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(12)].join("\n")
    );
    // Else the sweep asks nothing: every box came out exactly its text wide.
    assert!(
        narrower > 100,
        "only {narrower} boxes lost a step of their text's width"
    );
}

#[test]
fn a_nowrap_label_is_not_cut_in_a_box_sized_from_it() {
    assert_labels_whole("nowrap");
}

#[test]
fn a_wrapping_label_is_neither_cut_nor_wrapped_in_a_box_sized_from_it() {
    assert_labels_whole("normal");
}

/// The same for lines rinch breaks again after parley (an element's edge in
/// the label, #1426, and a seam where `white-space` changes, #1238), and under
/// a line clamp, whose "…" a second line would bring.
#[test]
fn a_label_of_inline_elements_and_a_clamped_one_stay_whole() {
    let clamp = "; display: -webkit-inline-box; -webkit-box-orient: vertical; \
                 -webkit-line-clamp: 1";
    for (kind, span_style, label_style) in [
        ("padded span", "padding: 0 1.3px", ""),
        ("nowrap span", "white-space: nowrap", ""),
        ("clamped", "", clamp),
    ] {
        let (mut narrower, mut wrong) = (0, Vec::new());
        for size in FONT_SIZES {
            for spacing in SPACINGS {
                let mut d = doc();
                let body = d.body();
                let mut texts = Vec::new();
                for word in LABELS {
                    let style = format!("font-size: {size}px; letter-spacing: {spacing}");
                    let row = element(&mut d, body, "", &style);
                    let style = format!("display: inline-block; padding: 0 9.6px{label_style}");
                    let label = element(&mut d, row, "label", &style);
                    let first = text(&mut d, label, &format!("{word} "));
                    let span = d.create_element("span");
                    d.set_attribute(span, "style", span_style);
                    d.append_child(label, span);
                    text(&mut d, span, "all the");
                    text(&mut d, label, " items");
                    texts.push((first, format!("`{word}` {size}px, spacing {spacing}")));
                }
                d.resolve_layout(800.0, 600.0);
                for (t, what) in texts {
                    let p = painted(&d, t);
                    narrower += usize::from(p.past > 0.0);
                    if p.cut.is_some() || p.lines != 1 {
                        wrong.push(format!("{what}: {p:?}"));
                    }
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{kind}: {} of them:\n{}",
            wrong.len(),
            wrong[..wrong.len().min(8)].join("\n")
        );
        assert!(narrower > 10, "{kind}: only {narrower} boxes lost a step");
    }
}

/// Beside a float of its own the text has the box's width less the float's:
/// the box was sized to hold both, on one line.
#[test]
fn a_label_beside_its_own_float_stays_on_its_line() {
    let mut wrong = Vec::new();
    for side in ["left", "right"] {
        for size in FONT_SIZES {
            for spacing in SPACINGS {
                let mut d = doc();
                let body = d.body();
                let mut texts = Vec::new();
                for label in LABELS {
                    let style = format!("font-size: {size}px; letter-spacing: {spacing}");
                    let row = element(&mut d, body, "", &style);
                    let style = "display: inline-block; padding: 0 9.6px";
                    let holder = element(&mut d, row, "label", style);
                    let style = format!("float: {side}; width: 15.3px; height: 10px");
                    element(&mut d, holder, "", &style);
                    let t = text(&mut d, holder, label);
                    texts.push((t, format!("{side}: `{label}` {size}px, spacing {spacing}")));
                }
                d.resolve_layout(800.0, 600.0);
                for (t, what) in texts {
                    let p = painted(&d, t);
                    if p.cut.is_some() || p.lines != 1 || p.height > 20.0 {
                        wrong.push(format!("{what}: {p:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// Preserved spaces that hang past the box are no overflow: the line ends at
/// the box's edge, to within the rounding of its sum.
#[test]
fn a_label_whose_preserved_spaces_hang_is_not_cut() {
    let mut wrong = Vec::new();
    for size in FONT_SIZES {
        for spacing in SPACINGS {
            let mut d = doc();
            let body = d.body();
            let mut texts = Vec::new();
            for label in LABELS {
                let style = format!(
                    "font-size: {size}px; letter-spacing: {spacing}; white-space: pre-wrap; \
                     width: 71.95541px"
                );
                let holder = element(&mut d, body, "label", &style);
                let t = text(&mut d, holder, &format!("{label}{}", " ".repeat(80)));
                texts.push((t, format!("`{label}` {size}px, spacing {spacing}")));
            }
            d.resolve_layout(800.0, 600.0);
            for (t, what) in texts {
                let p = painted(&d, t);
                if p.cut.is_some() {
                    wrong.push(format!("{what}: {p:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// The breaker's record of the nearest width it turned a piece away at can
/// read as the box's own width: a `text-indent` added to the piece rounds to
/// it, and spaces hung in part on one line hide what another line lost.
#[test]
fn a_near_miss_the_breakers_record_hides_is_still_found() {
    for (kind, style, lines) in [
        ("indent", "text-indent: 1.7em", 1),
        ("padded indent", "text-indent: 1.7em; padding: 0 9.6px", 1),
        ("hung line", "white-space: pre-wrap; padding: 0 9.6px", 2),
        ("line then float", "padding: 0 9.6px", 2),
        ("empty float", "padding: 0 9.6px", 1),
        ("empty float", "text-indent: 1.7em; padding: 0 9.6px", 1),
    ] {
        let mut wrong = Vec::new();
        for size in FONT_SIZES {
            for spacing in SPACINGS {
                let mut d = doc();
                let body = d.body();
                let mut texts = Vec::new();
                for label in LABELS {
                    let row_style = format!("font-size: {size}px; letter-spacing: {spacing}");
                    let row = element(&mut d, body, "", &row_style);
                    let holder_style = format!("display: inline-block; {style}");
                    let holder = element(&mut d, row, "label", &holder_style);
                    let t = match kind {
                        "hung line" => {
                            let both = format!("{label}\u{a0}\n{label} ");
                            text(&mut d, holder, &both)
                        }
                        "line then float" => {
                            let t = text(&mut d, holder, label);
                            let br = d.create_element("br");
                            d.append_child(holder, br);
                            let float = "float: left; width: 5px; height: 10px";
                            element(&mut d, holder, "", float);
                            text(&mut d, holder, "x");
                            t
                        }
                        "empty float" => {
                            element(&mut d, holder, "", "float: left");
                            text(&mut d, holder, label)
                        }
                        _ => text(&mut d, holder, label),
                    };
                    texts.push((t, format!("`{label}` {size}px, spacing {spacing}")));
                }
                d.resolve_layout(800.0, 600.0);
                for (t, what) in texts {
                    let p = painted(&d, t);
                    let tall = p.height > 20.0 * lines as f32;
                    if p.cut.is_some() || p.lines != lines || tall {
                        wrong.push(format!("{what}: {p:?}"));
                    }
                }
            }
        }
        let some = wrong[..wrong.len().min(8)].join("\n");
        assert!(wrong.is_empty(), "{kind}: {} of them:\n{some}", wrong.len());
    }
}

/// The allowance hides no real overflow: a box narrower than its text by
/// Chrome's smallest unit, or by a quarter of it, cuts the label, and wraps
/// one that may wrap; one as wide as the text does neither.
#[test]
fn a_label_wider_than_its_box_by_a_chrome_unit_is_still_cut_and_wrapped() {
    for size in FONT_SIZES {
        for label in ["Play", "Save as"] {
            let run = |white_space: &str, width: Option<f32>| {
                let mut d = doc();
                let body = d.body();
                let width = width.map_or("max-content".to_string(), |w| format!("{w}px"));
                let style =
                    format!("font-size: {size}px; white-space: {white_space}; width: {width}");
                let holder = element(&mut d, body, "label", &style);
                let t = text(&mut d, holder, label);
                d.resolve_layout(800.0, 600.0);
                let root = d.tree.get(t.0).unwrap().ifc_root.unwrap();
                let own = d.tree.get(root).unwrap().text_layout.as_ref().unwrap();
                (own.layout.width(), painted(&d, t))
            };
            let (own, _) = run("nowrap", None);
            let (_, fits) = run("nowrap", Some(own));
            assert!(fits.cut.is_none(), "{label} {size}px: {fits:?}");
            for short in [CHROME_UNIT, CHROME_UNIT / 4.0] {
                let (_, p) = run("nowrap", Some(own - short));
                let cut = p.cut.as_ref().is_some_and(|l| l[0].ends_with('\u{2026}'));
                assert!(cut, "{label} {size}px, {short}px too narrow: {p:?}");
                let (_, p) = run("normal", Some(own - short));
                let lines = label.split(' ').count();
                assert_eq!(p.lines, lines, "{label} {size}px, {short}px short: {p:?}");
            }
        }
    }
}

/// `Save as` before a float, in a box of `width` px (`None`: its own width):
/// that width, how many lines paint has, and the height the measure gave.
fn before_a_float(side: &str, style: &str, label: &str, width: Option<f32>) -> (f32, usize, f32) {
    let mut d = doc();
    let body = d.body();
    let width = width.map_or("max-content".to_string(), |w| format!("{w}px"));
    let holder = element(
        &mut d,
        body,
        "",
        &format!("overflow: hidden; {style}; width: {width}"),
    );
    let t = text(&mut d, holder, label);
    let float = format!("float: {side}; width: 15.3px; height: 10px");
    element(&mut d, holder, "", &float);
    d.resolve_layout(800.0, 600.0);
    let p = painted(&d, t);
    let root = d.tree.get(t.0).unwrap().ifc_root.unwrap();
    let own = d.tree.get(root).unwrap().text_layout.as_ref().unwrap();
    (own.max_width, p.lines, p.height)
}

/// A box a hair too narrow for its text and the float after it is as tall as
/// the lines it paints (#3925): the measure let the float beside the text with
/// 0.01px to spare, paint then had 0.001px, and broke a second line below the
/// box. Swept in steps finer than either, across both.
#[test]
fn a_float_after_text_fits_in_measure_as_in_paint() {
    let (mut wrong, mut beside, mut below) = (Vec::new(), 0, 0);
    for side in ["left", "right"] {
        for (style, indent) in [
            ("font-size: 16px", 0.0),
            ("font-size: 12.35px; letter-spacing: 0.02em", 0.0),
            ("font-size: 13.3px", 22.61),
            ("font-size: 14.4px; padding: 0 9.6px", -3.1),
        ] {
            let (own, lines, height) = before_a_float(side, style, "Save as", None);
            assert_eq!((lines, height), (1, 20.0), "{side}, {style}: its own width");
            // As wide as the indent, the text and the float together.
            let own = own + indent;
            let style = &format!("{style}; text-indent: {indent}px");
            let steps = (0..60)
                .map(|i| i as f32 * 0.0002)
                .chain((0..40).map(|i| 0.0008 + i as f32 * 0.00001))
                .chain([CHROME_UNIT, 1.0]);
            for short in steps {
                let (_, lines, height) = before_a_float(side, style, "Save as", Some(own - short));
                // One line with the float beside it, or below it (30px), as
                // Chrome 159 has it in a box 1px short.
                match (lines, height) {
                    (1, 20.0) if short < CHROME_UNIT / 4.0 => beside += 1,
                    (1, 30.0) if short > 0.0005 => below += 1,
                    _ => wrong.push(format!(
                        "{side}, {style}, {short} short: {lines} lines, {height}px"
                    )),
                }
            }
        }
    }
    let some = wrong[..wrong.len().min(12)].join("\n");
    assert!(wrong.is_empty(), "{} of them:\n{some}", wrong.len());
    assert!(beside > 40 && below > 40, "{beside} beside, {below} below");
}

/// A `text-indent` counts in what a line has to fit, either way (#3924): a
/// negative one pulls the text out of the box's start edge, so a box sized
/// from it is narrower than the text and still holds its end, and a positive
/// one pushes it past the end of a box as wide as the text. Chrome 159, by
/// its pixels: `Save as` at `-12px` is whole from 46px and cut at 45, at
/// `12px` whole from 70 and cut at 68.
#[test]
fn an_indented_label_is_cut_where_its_end_leaves_the_box() {
    let mut wrong = Vec::new();
    for direction in ["ltr", "rtl"] {
        for indent in ["-2.3px", "-12px", "-0.7em", "12px"] {
            for size in FONT_SIZES {
                // Each `(label, width)` in a box of its own: how wide the box
                // is, and what is cut.
                let run = |boxes: &[(&str, String)]| -> Vec<(f32, Option<Vec<String>>)> {
                    let mut d = doc();
                    let body = d.body();
                    let texts: Vec<_> = boxes
                        .iter()
                        .map(|(label, width)| {
                            let style = format!(
                                "font-size: {size}px; white-space: nowrap; direction: {direction}; \
                                 text-indent: {indent}; width: {width}"
                            );
                            let holder = element(&mut d, body, "label", &style);
                            text(&mut d, holder, label)
                        })
                        .collect();
                    d.resolve_layout(800.0, 600.0);
                    let own = |t: NodeId| {
                        let root = d.tree.get(t.0).unwrap().ifc_root.unwrap();
                        let root = d.tree.get(root).unwrap();
                        root.text_layout.as_ref().unwrap().max_width
                    };
                    texts
                        .iter()
                        .map(|&t| (own(t), painted(&d, t).cut))
                        .collect()
                };
                let what = format!("{direction}, {indent}, {size}px");
                let auto: Vec<_> = LABELS
                    .iter()
                    .map(|l| (*l, "max-content".to_string()))
                    .collect();
                let mut near = Vec::new();
                for (label, (own, cut)) in LABELS.iter().zip(run(&auto)) {
                    if cut.is_some() {
                        wrong.push(format!("{what}: `{label}` in its own width: {cut:?}"));
                    }
                    if own > 1.0 {
                        near.extend(
                            [(-0.6, true), (CHROME_UNIT, false), (1.0, false)]
                                .map(|(short, whole)| (*label, own - short, short, whole)),
                        );
                    }
                }
                assert!(near.len() > LABELS.len(), "{what}: boxes to narrow");
                let boxes: Vec<_> = near.iter().map(|n| (n.0, format!("{}px", n.1))).collect();
                for ((label, _, short, whole), (_, cut)) in near.iter().zip(run(&boxes)) {
                    if cut.is_none() != *whole {
                        wrong.push(format!("{what}: `{label}`, {short}px short: {cut:?}"));
                    }
                }
            }
        }
    }
    let some = wrong[..wrong.len().min(12)].join("\n");
    assert!(wrong.is_empty(), "{} of them:\n{some}", wrong.len());
}
