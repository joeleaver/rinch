//! #3833, #3834: `font-size-adjust` on the generated axis face, against
//! Chrome 159 over #3832's case matrix: 9 font sizes (10 to 64px), 49
//! factors (0.45 to 0.75 in steps of 1/160), `ch-width` and `ex-height`,
//! `font-optical-sizing: auto` and `none`, 1764 cases. The axis face's `0`
//! moves from 400 to 800 units along `opsz` 8-72 and its x-height from 500 to
//! 700, so each case's used size depends on every rounding Chrome makes on
//! the way (Parley Fork item 32).
//!
//! Chrome's answers (`font_size_adjust_chrome_3833/chrome_159.txt`) were
//! measured in headless Chrome 159 on Linux with one `FontFace` per case,
//! so no case finds a font another made (Chrome's font caches outlive the
//! element; one page of every case measured differently in 7 cases). Each
//! row is in 1/64 px: the drawn size (a hundred `x`s, each half an em, over
//! 50), and `10ch`, `10ex` and `10cap` widths.
//!
//! The counts are pinned exactly, as the perf baselines are: a change that
//! moves one says which way. Before #3833 and #3834 the drawn sizes matched
//! in 423, 441, 266 and 440 cases (`ch-width` and `ex-height` under `auto`,
//! then under `none`), and the units were read at the drawn size: 1960 of
//! the 5292 `10ch`, `10ex` and `10cap` widths were Chrome's, 5289 since
//! and 5286 since #3864.

use parley::fontique::{Blob, FontInfoOverride, FontStyle, FontWeight, FontWidth};
use parley::style::FontSizeAdjust;
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const CHROME: &str = include_str!("font_size_adjust_chrome_3833/chrome_159.txt");

struct Case {
    size: f32,
    basis: &'static str,
    factor: &'static str,
    optical: &'static str,
    /// Chrome's drawn size, `10ch`, `10ex` and `10cap`, in 1/64 px.
    chrome: [i64; 4],
}

fn cases() -> Vec<Case> {
    CHROME
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&'static str> = l.split(' ').collect();
            let n = |i: usize| f[i].parse::<i64>().unwrap();
            Case {
                size: f[0].parse().unwrap(),
                basis: f[1],
                factor: f[2],
                optical: f[3],
                chrome: [n(4), n(5), n(6), n(7)],
            }
        })
        .collect()
}

/// The group a case is counted in: basis, then optical sizing.
fn group(c: &Case) -> usize {
    usize::from(c.basis == "ex-height") + 2 * usize::from(c.optical == "none")
}

/// The drawn sizes that are Chrome's, by [`group`]: parley's used size,
/// which sizes the text and the provider's units alike.
#[test]
fn drawn_sizes_are_chromes() {
    let mut fcx = parley::FontContext::new();
    fcx.collection
        .register_fonts(Blob::new(std::sync::Arc::new(AXIS)), None);
    let family = fcx.collection.family_by_name("Rinch Axis Test").unwrap();
    let face = &family.fonts()[0];
    let synthesis = face.synthesis(FontWidth::NORMAL, FontStyle::Normal, FontWeight::NORMAL);
    let data = parley::FontData::new(Blob::new(std::sync::Arc::new(AXIS)), 0);
    let mut exact = [0; 4];
    for c in cases() {
        let factor: f32 = c.factor.parse().unwrap();
        let adjust = match c.basis {
            "ch-width" => FontSizeAdjust::ChWidth(factor),
            _ => FontSizeAdjust::ExHeight(factor),
        };
        let used = adjust.used_size(&data, synthesis, &[], c.size, 1.0, c.optical == "auto");
        exact[group(&c)] += usize::from((used.size * 64.0) as i64 == c.chrome[0]);
    }
    // The two left are 12px `0.7` and 16px `0.525`, 1/64 px under. Before
    // #3864 the one left was 16px `0.49375` under `none`, 1/64 px over, but
    // `from-font` changed about 1 size in 170: an aspect is now read as the
    // unit is (`units * (size / upem)`), which no size moves under.
    assert_eq!(exact, [441, 439, 441, 441]);
}

/// `10ch`, `10ex` and `10cap` in rinch, by [`group`], that are exactly
/// Chrome's: its layout unit, the width rounded down to 1/64 px. Before
/// #3833 every unit was read at the drawn size.
#[test]
fn units_are_chromes() {
    let mut d = RinchDocument::new();
    d.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(AXIS)),
        Some(FontInfoOverride {
            family_name: Some("AxisFace"),
            ..Default::default()
        }),
    );
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0; font-family: AxisFace");
    let cases = cases();
    let blocks: Vec<[NodeId; 3]> = cases
        .iter()
        .map(|c| {
            ["ch", "ex", "cap"].map(|unit| {
                let b = d.create_element("div");
                let style = format!(
                    "height: 1px; font-size: {}px; font-size-adjust: {} {}; \
                     font-optical-sizing: {}; width: 10{unit}",
                    c.size, c.basis, c.factor, c.optical
                );
                d.set_attribute(b, "style", &style);
                d.append_child(body, b);
                b
            })
        })
        .collect();
    d.resolve_layout(800.0, 600.0);
    let width = |b: NodeId| match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    };
    let mut exact = [[0; 3]; 4];
    let mut missed = Vec::new();
    for (c, blocks) in cases.iter().zip(&blocks) {
        for (unit, &b) in blocks.iter().enumerate() {
            let got = (f64::from(width(b)) * 64.0).floor() as i64;
            if got == c.chrome[unit + 1] {
                exact[group(c)][unit] += 1;
            } else {
                missed.push(format!(
                    "{}px {} {} {}: 10{} {got}/64, Chrome {}/64",
                    c.size,
                    c.basis,
                    c.factor,
                    c.optical,
                    ["ch", "ex", "cap"][unit],
                    c.chrome[unit + 1]
                ));
            }
        }
    }
    assert_eq!(
        exact,
        [[441; 3], [439; 3], [441; 3], [441; 3]],
        "missed: {missed:#?}"
    );
    // Only the cases whose drawn size is 1/64 px under Chrome's
    // (`drawn_sizes_are_chromes`), each unit with it.
    assert_eq!(
        missed,
        [
            "12px ex-height 0.70000 auto: 10ch 4603/64, Chrome 4608/64",
            "12px ex-height 0.70000 auto: 10ex 5372/64, Chrome 5376/64",
            "12px ex-height 0.70000 auto: 10cap 8319/64, Chrome 8325/64",
            "16px ex-height 0.52500 auto: 10ch 4603/64, Chrome 4608/64",
            "16px ex-height 0.52500 auto: 10ex 5372/64, Chrome 5376/64",
            "16px ex-height 0.52500 auto: 10cap 8319/64, Chrome 8325/64",
        ]
    );
}
