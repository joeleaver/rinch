//! #3847: `ex`, `ch` and `cap` with no `font-size-adjust`, against Chrome 159
//! over a sweep of font sizes: every size from 10 to 64px that Stylo's
//! quantization of a computed font size to 10 bits keeps (steps of 1/64,
//! 1/32 and 1/16 px, 1409 sizes; any other size computes to a different one
//! in rinch, #3861), on the generated axis face (under
//! `font-optical-sizing: auto` and `none`) and the bundled Inter: 4227 cases,
//! each unit's width in 1/64 px.
//!
//! Chrome's answers (`font_units_chrome_3847/chrome_159.txt`) were measured
//! in headless Chrome 159.0.8154.58 on Linux with one `FontFace` per case, so
//! no case finds a font another made: Chrome's font cache keys a font by its
//! effective size in truncated hundredths and keeps it past the element, so
//! on one page 10.10px and 10.11px (1010.99994 hundredths in `f32`) share the
//! first one's font (18 of 5401 Inter sizes in steps of 0.01px measured
//! differently on one page).
//!
//! Chrome makes every font at its **effective** size, the computed size in
//! whole hundredths, adjusted or not, and reads its units there: a height is
//! its fraction of that size, an advance FreeType's linear advance with the
//! face set at that size in whole 1/64 px (Parley Fork item 33). Before #3847
//! rinch read each unit as its fraction of the computed size: Inter's `10ch`
//! at 10.11px was 63.78 (4081/64), Chrome's 63.671875 (4075/64).
//!
//! The counts are pinned exactly, as the perf baselines are: a change that
//! moves one says which way.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const MISS: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTestCcmp.ttf");
const CHROME: &str = include_str!("font_units_chrome_3847/chrome_159.txt");

const GROUPS: [&str; 3] = ["axis-auto", "axis-none", "inter"];

fn doc() -> RinchDocument {
    let mut d = RinchDocument::new();
    for (bytes, family) in [(AXIS, "AxisFace"), (INTER, "InterT"), (MISS, "Miss")] {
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

fn width(d: &RinchDocument, b: NodeId) -> f32 {
    match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    }
}

/// The style a group's cases are laid out in.
fn group_style(group: &str) -> &'static str {
    match group {
        "axis-auto" => "font-family: AxisFace",
        "axis-none" => "font-family: AxisFace; font-optical-sizing: none",
        _ => "font-family: InterT",
    }
}

/// `10ch`, `10ex` and `10cap` in rinch that are exactly Chrome's, by group
/// ([`GROUPS`]) and unit: its layout unit, the width rounded down to 1/64 px.
#[test]
fn unadjusted_units_are_chromes() {
    let mut d = doc();
    let body = d.body();
    let cases: Vec<(usize, &str, [i64; 3])> = CHROME
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let group = GROUPS.iter().position(|g| *g == f[0]).unwrap();
            let n = |i: usize| f[i].parse::<i64>().unwrap();
            (group, f[1], [n(2), n(3), n(4)])
        })
        .collect();
    let blocks: Vec<[NodeId; 3]> = cases
        .iter()
        .map(|(group, size, _)| {
            ["ch", "ex", "cap"].map(|unit| {
                let b = d.create_element("div");
                let style = format!(
                    "height: 1px; {}; font-size: {size}px; width: 10{unit}",
                    group_style(GROUPS[*group])
                );
                d.set_attribute(b, "style", &style);
                d.append_child(body, b);
                b
            })
        })
        .collect();
    d.resolve_layout(800.0, 600.0);
    let mut exact = [[0; 3]; 3];
    let mut missed = Vec::new();
    for ((group, size, chrome), blocks) in cases.iter().zip(&blocks) {
        for (unit, &b) in blocks.iter().enumerate() {
            // Stylo quantizes a computed font size to 10 bits (#3861):
            // every size here is one it keeps.
            let kept = d.tree.get(b.0).unwrap().computed_style.font_size;
            assert_eq!(kept, size.parse::<f32>().unwrap(), "{size}px");
            let got = (f64::from(width(&d, b)) * 64.0).floor() as i64;
            if got == chrome[unit] {
                exact[*group][unit] += 1;
            } else {
                missed.push(format!(
                    "{} {size}px: 10{} {got}/64, Chrome {}/64",
                    GROUPS[*group],
                    ["ch", "ex", "cap"][unit],
                    chrome[unit]
                ));
            }
        }
    }
    // Of 1409 each, by group (the axis face under `auto`, under `none`,
    // Inter) and unit (`10ch`, `10ex`, `10cap`). Before #3847, 2101 of
    // the 12681: [[204, 299, 251], [117, 215, 201], [217, 322, 275]].
    assert_eq!(
        exact,
        [[1409, 1408, 1409], [1409; 3], [1409; 3]],
        "missed: {missed:#?}"
    );
    // One x-height 1/64 px short: the axis face's at `opsz` 56.25 is its
    // whole units times the `f32` scale, 36.618748px, ten of them 23435.99
    // 1/64 px, where Chrome's is at least 36.61875. Multiplying the units by the size before dividing does not
    // recover it, and loses 19 others here and 22 in #3833's matrix.
    assert_eq!(
        missed,
        ["axis-auto 56.25px: 10ex 23435/64, Chrome 23436/64"]
    );
}

/// A face with no `0` reads `ch` as half an em of its effective size, the
/// size in whole hundredths, with or without an adjustment (#3847). Chrome
/// 159's `1000ch` of "Miss" (no `0`, `x`, `H` or `水`): 323200/64 px at
/// 10.11px (5.05px each, half of 10.10; Stylo computes 10.109375px, #3861,
/// whose hundredths are the same) and 246400/64 under
/// `font-size-adjust: 0.61` (3.85, half the effective 7.70, where the drawn
/// size is 7.6875px). Its `1000ex` (the ascent, 800 units, at the effective
/// size) is 517120/64 and 394240/64.
#[test]
fn a_missing_zero_is_half_the_effective_size() {
    let mut d = doc();
    let body = d.body();
    let cases = [
        ("", 1000.0, "ch", 323_200),
        ("", 1000.0, "ex", 517_120),
        ("font-size-adjust: 0.61", 1000.0, "ch", 246_400),
        ("font-size-adjust: 0.61", 1000.0, "ex", 394_240),
    ];
    let blocks: Vec<NodeId> = cases
        .iter()
        .map(|(style, n, unit, _)| {
            let b = d.create_element("div");
            let style = format!(
                "height: 1px; font-family: Miss; font-size: 10.11px; {style}; width: {n}{unit}"
            );
            d.set_attribute(b, "style", &style);
            d.append_child(body, b);
            b
        })
        .collect();
    d.resolve_layout(800.0, 600.0);
    for ((style, n, unit, chrome), b) in cases.iter().zip(blocks) {
        let got = (f64::from(width(&d, b)) * 64.0).floor() as i64;
        assert_eq!(got, *chrome, "{n}{unit} with `{style}`");
    }
}
