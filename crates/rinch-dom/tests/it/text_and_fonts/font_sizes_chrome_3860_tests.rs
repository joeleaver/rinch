//! #3861, #3860, #3864: font sizes that are not whole pixels, against
//! headless Chrome 159 on Linux (`font_sizes_chrome_3860/`, one `FontFace` per
//! case, since Chrome's font cache outlives an element).
//!
//! - The **computed** size is the specified one (#3861): Stylo rounded it to
//!   10 bits, 10.051px to 10.046875px, and with it every `em`.
//! - Text is **drawn** at that in whole hundredths, then in whole 1/64 px,
//!   both rounded down (#3860); its line and a text control's width are read
//!   at the hundredths alone, the **effective** size.
//! - `font-size-adjust: from-font` leaves every size alone (#3864).

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const SIZES: &str = include_str!("font_sizes_chrome_3860/sizes.txt");
const LINES: &str = include_str!("font_sizes_chrome_3860/lines.txt");
const PARAGRAPHS: &str = include_str!("font_sizes_chrome_3860/paragraphs.txt");

fn doc() -> RinchDocument {
    let mut d = RinchDocument::new();
    for (bytes, family) in [(AXIS, "AxisFace"), (INTER, "InterT")] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            }),
        );
    }
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    d
}

fn add(d: &mut RinchDocument, tag: &str, style: &str, text: &str) -> NodeId {
    let e = d.create_element(tag);
    d.set_attribute(e, "style", style);
    if !text.is_empty() {
        let t = d.create_text(text);
        d.append_child(e, t);
    }
    let body = d.body();
    d.append_child(body, e);
    e
}

fn rows(data: &'static str) -> Vec<Vec<&'static str>> {
    data.lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split(' ').collect())
        .collect()
}

fn width(d: &RinchDocument, b: NodeId) -> f32 {
    match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    }
}

/// The font sizes of the glyph runs of `b`'s text.
fn drawn_sizes(d: &RinchDocument, b: NodeId) -> Vec<f32> {
    let layout = &d
        .tree
        .get(b.0)
        .unwrap()
        .text_layout
        .as_ref()
        .unwrap()
        .layout;
    layout
        .lines()
        .flat_map(|l| l.runs().map(|r| r.font_size()).collect::<Vec<_>>())
        .collect()
}

/// Computed sizes, units, and drawn sizes: 239 sizes between 10 and 64px, on the axis face (`font-optical-sizing: auto` and
/// `none`) and Inter, unadjusted, under `from-font` and `ch-width
/// from-font`. Chrome's text on the axis face is 20 `x`s of half an em, so
/// its width in 1/64 px is ten times the drawn size in 1/64 px, or one more
/// where Chrome rounded it up.
#[test]
fn sizes_units_and_from_font_are_chromes() {
    const ADJUST: [&str; 3] = [
        "",
        "font-size-adjust: from-font;",
        "font-size-adjust: ch-width from-font;",
    ];
    // Style index, unit, column.
    const UNITS: [(usize, &str, usize); 5] = [
        (0, "ch", 4),
        (0, "ex", 5),
        (0, "cap", 6),
        (1, "ex", 8),
        (2, "ch", 10),
    ];
    let mut d = doc();
    let cases = rows(SIZES);
    assert_eq!(cases.len(), 239);
    let nodes: Vec<([NodeId; 5], [NodeId; 3])> = cases
        .iter()
        .map(|c| {
            let font = match c[0] {
                "axis-auto" => "font-family: AxisFace;",
                "axis-none" => "font-family: AxisFace; font-optical-sizing: none;",
                _ => "font-family: InterT;",
            };
            let base = format!("{font} font-size: {}px;", c[1]);
            let units = UNITS.map(|(adjust, unit, _)| {
                let style = format!("{base} {} height: 1px; width: 10{unit}", ADJUST[adjust]);
                add(&mut d, "div", &style, "")
            });
            let texts = ADJUST.map(|adjust| {
                add(
                    &mut d,
                    "div",
                    &format!("{base} {adjust}"),
                    "xxxxxxxxxxxxxxxxxxxx",
                )
            });
            (units, texts)
        })
        .collect();
    d.resolve_layout(8000.0, 600.0);
    let mut missed = Vec::new();
    for (c, (units, texts)) in cases.iter().zip(&nodes) {
        let computed = d.tree.get(units[0].0).unwrap().computed_style.font_size;
        let chrome: f32 = c[2].strip_suffix("px").unwrap().parse().unwrap();
        if computed != chrome {
            missed.push(format!("{} {}px computes to {computed}", c[0], c[1]));
        }
        for (&(adjust, unit, column), &b) in UNITS.iter().zip(units) {
            let got = (f64::from(width(&d, b)) * 64.0).floor() as i64;
            if got != c[column].parse::<i64>().unwrap() {
                missed.push(format!(
                    "{} {}px {} 10{unit} {got}, Chrome {}",
                    c[0], c[1], ADJUST[adjust], c[column]
                ));
            }
        }
        if c[0] != "inter" {
            for ((text, adjust), column) in texts.iter().zip(ADJUST).zip([3, 7, 9]) {
                let drawn = (c[column].parse::<i64>().unwrap() / 10) as f32 / 64.0;
                let got = drawn_sizes(&d, *text);
                if got != [drawn] {
                    missed.push(format!(
                        "{} {}px {adjust} drawn at {got:?}, Chrome {drawn}",
                        c[0], c[1]
                    ));
                }
            }
        }
    }
    assert_eq!(missed, Vec::<String>::new(), "{} missed", missed.len());
}

/// Inter's `line-height: normal`, first baseline, and the widths of
/// `<input size=20>` and `<textarea cols=20>`, at 433 sizes chosen around
/// those its ascent and descent round over at. Read at the computed size, 95
/// lines and 17 inputs were a pixel off; at the drawn size, 103 and 32.
#[test]
fn lines_and_text_controls_are_read_at_the_effective_size() {
    let mut d = doc();
    let cases = rows(LINES);
    assert_eq!(cases.len(), 433);
    let nodes: Vec<[NodeId; 3]> = cases
        .iter()
        .map(|c| {
            let font = format!("font-family: InterT; font-size: {}px;", c[0]);
            let p = add(&mut d, "div", &font, "x");
            let control = format!("{font} display: block; padding: 0; border: 0; overflow: hidden");
            let input = add(&mut d, "input", &control, "");
            d.set_attribute(input, "size", "20");
            let area = add(&mut d, "textarea", &control, "");
            d.set_attribute(area, "cols", "20");
            [p, input, area]
        })
        .collect();
    d.resolve_layout(8000.0, 600.0);
    let mut missed = Vec::new();
    for (c, nodes) in cases.iter().zip(&nodes) {
        let chrome = |i: usize| c[i].parse::<f32>().unwrap();
        let node = |i: usize| d.tree.get(nodes[i].0).unwrap();
        let line = node(0)
            .text_layout
            .as_ref()
            .unwrap()
            .layout
            .lines()
            .next()
            .unwrap();
        let got = [
            node(0).layout.height,
            line.metrics().baseline,
            node(1).layout.width,
            node(2).layout.width,
        ];
        let want = [chrome(1), chrome(2), chrome(3), chrome(4)];
        if got != want {
            missed.push(format!("{}px {got:?}, Chrome {want:?}", c[0]));
        }
    }
    assert_eq!(missed, Vec::<String>::new(), "{} missed", missed.len());
}

/// An inline element's box is its font's at its own size, whichever size of
/// the font was laid out first (its metrics are kept once per font): Inter's
/// ascent at 16px is exactly 15.5px, which a hair under would round to 15.
#[test]
fn an_inline_box_does_not_depend_on_the_size_laid_out_first() {
    let heights = |first: &str| {
        let mut d = doc();
        let spans = [first, "16", "48"].map(|size| {
            let div = add(&mut d, "div", "", "");
            let span = d.create_element("span");
            let style = format!("font-family: InterT; font-size: {size}px");
            d.set_attribute(span, "style", &style);
            let text = d.create_text("x");
            d.append_child(span, text);
            d.append_child(div, span);
            span
        });
        d.resolve_layout(800.0, 600.0);
        [spans[1], spans[2]].map(|s| d.bounding_rect(s).unwrap().height)
    };
    for first in ["16", "13.3333", "11.2", "16.8", "8.26", "8.39", "0.005"] {
        assert_eq!(heights(first), [20.0, 59.0], "after {first}px");
    }
}

/// A font size above 0 whose effective size is 0 (under 0.01px) lays out as
/// `font-size: 0` does, as in Chrome 159, and the control and the line take
/// their font's metrics once the size grows.
#[test]
fn a_size_under_a_hundredth_of_a_px_is_laid_out_as_0() {
    let mut d = doc();
    let at = |size: &str| {
        format!("font-family: InterT; font-size: {size}px; padding: 0; border: 0; width: 10px")
    };
    let [zero, tiny, big] = ["0", "0.005", "20"].map(|size| {
        let div = add(&mut d, "div", "font: 16px InterT", "");
        let input = d.create_element("input");
        d.set_attribute(input, "style", &at(size));
        d.append_child(div, input);
        (div, input)
    });
    d.resolve_layout(800.0, 600.0);
    let place = |d: &mut RinchDocument, (div, input): (NodeId, NodeId)| {
        let (outer, inner) = (
            d.bounding_rect(div).unwrap(),
            d.bounding_rect(input).unwrap(),
        );
        (inner.y - outer.y, inner.height, outer.height)
    };
    assert_eq!(place(&mut d, zero), (16.0, 0.0, 20.0));
    assert_eq!(place(&mut d, tiny), (16.0, 0.0, 20.0));
    d.set_attribute(tiny.1, "style", &at("20"));
    d.resolve_layout(800.0, 600.0);
    assert_eq!(place(&mut d, tiny), place(&mut d, big));
}

/// A 3,000-character paragraph of Inter breaks where Chrome breaks it, at 15
/// sizes an app's `rem`s and zoom levels compute to and 2 widths, but for two
/// lines that fit or miss their box by under 1/64 px: `FreeType` rounds each
/// advance to 1/65536 px, which rinch does not. `20em` is Chrome's.
#[test]
fn paragraphs_wrap_where_chrome_wraps_them() {
    let mut d = doc();
    let mut cases = rows(PARAGRAPHS);
    let text = cases.pop().unwrap().join(" ");
    assert_eq!(cases.len(), 30);
    let nodes: Vec<[NodeId; 2]> = cases
        .iter()
        .map(|c| {
            let font = format!("font-family: InterT; font-size: {}px;", c[0]);
            [
                add(&mut d, "div", &format!("{font} width: {}px", c[1]), &text),
                add(
                    &mut d,
                    "div",
                    &format!("{font} width: 20em; height: 1em"),
                    "",
                ),
            ]
        })
        .collect();
    d.resolve_layout(1000.0, 600.0);
    let mut missed = Vec::new();
    let mut disputed = Vec::new();
    for (c, [p, em]) in cases.iter().zip(&nodes) {
        let want: Vec<usize> = c[8].split(',').map(|n| n.parse().unwrap()).collect();
        let layout = &d
            .tree
            .get(p.0)
            .unwrap()
            .text_layout
            .as_ref()
            .unwrap()
            .layout;
        let got: Vec<usize> = layout.lines().map(|l| l.text_range().start).collect();
        if got != want {
            let at = got.iter().zip(&want).position(|(a, b)| a != b).unwrap();
            let end = got[at].max(want[at]);
            disputed.push((c[0], c[1], text[got[at - 1]..end].trim_end().to_string()));
        }
        let twenty = (width(&d, *em) * 64.0).floor() / 64.0;
        if twenty != c[5].parse::<f32>().unwrap() {
            missed.push(format!("{}px: 20em is {twenty}, Chrome {}", c[0], c[5]));
        }
    }
    assert_eq!(missed, Vec::<String>::new(), "{} missed", missed.len());
    // The longer of the two answers for each disputed line, on one line.
    let longer: Vec<NodeId> = disputed
        .iter()
        .map(|(size, _, line)| {
            let style = format!("font-family: InterT; font-size: {size}px; white-space: nowrap");
            add(&mut d, "div", &style, line)
        })
        .collect();
    d.resolve_layout(1000.0, 600.0);
    let over: Vec<f32> = disputed
        .iter()
        .zip(longer)
        .map(|((_, width, _), b)| {
            let layout = &d
                .tree
                .get(b.0)
                .unwrap()
                .text_layout
                .as_ref()
                .unwrap()
                .layout;
            layout.width() - width.parse::<f32>().unwrap()
        })
        .collect();
    let cases: Vec<_> = disputed
        .iter()
        .map(|(size, width, _)| (*size, *width))
        .collect();
    assert_eq!(
        cases,
        [("14.4", "333"), ("33.6", "777")],
        "over by {over:?}"
    );
    assert!(over.iter().all(|px| px.abs() < 1.0 / 64.0), "{over:?}");
}
