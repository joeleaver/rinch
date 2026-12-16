//! #3717: `font-size-adjust` against faces that lack the metric it reads, and
//! its 1/64px step at a device pixel ratio of 2, as Chrome 159.0.8154.58
//! (Linux, headless) gives them.
//!
//! The faces are rinch's ink test faces (`assets/fonts/ink-test`, 1000 units
//! per em, an 800-unit ascent, no OS/2 x-height or cap height): "Miss"
//! (`RinchInkTestCcmp.ttf`) has no `x`, `H`, `0` or `水` glyph, "Ink"
//! (`RinchInkTest.ttf`) has an `x` with no outline and no `H`, `0` or `水`.
//! One block per case, styled `font-family: <face>; font-size: 20px;
//! font-size-adjust: <value>; width: 10<unit>`, its width read with
//! `getBoundingClientRect`:
//!
//! | face | `font-size-adjust` | `10ex` | `10ch` | `10cap` | `10ic` |
//! |---|---|---|---|---|---|
//! | Miss | `none`, `from-font`, `ch-width 0.5` | 160 | 100 | 160 | 200 |
//! | Miss | `0.6` | 120 | 75 | 120 | 200 |
//! | Miss | `cap-height 0.9` | 180 | 112.5 | 180 | 200 |
//! | Miss | `ic-width 0.9`, `ic-height 0.9` | 144 | 90 | 144 | 200 |
//! | Ink | `none`, `from-font`, `ch-width 0.5` | 100 | 100 | 160 | 200 |
//! | Ink | `0.6` | 100 | 60 | 96 | 200 |
//!
//! So Chrome sizes the text (the used size is `10ch / 5`, the `0` fallback
//! being half an em of it) at an x-height of the **ascent** for a face with
//! no `x` (Skia's height of a missing glyph, 15px at `0.6`), and at an aspect
//! of `1` for an `x` with no ink (12px). Its `ex` unit is the ascent too for
//! the first, and half an em of the *computed* size for the second; `ch` is
//! half an em of the used size; `cap` the ascent at the used size; `ic` one
//! computed em. Before the fix rinch's `ex` and `ch` were half a computed em
//! for both faces, and the text was sized at Stylo's `0.5` aspect (24px at
//! `0.6`), so `cap` was 192 and `ch` 100 for Miss at `0.6`; for Ink,
//! `from-font` halved the size.
//!
//! The used size does not depend on the device pixel ratio: Chrome's numbers
//! at ratios 1, 2 and 3 are identical, the used size whole 1/64 **CSS** px.
//! A thousand `x`s of the axis face (`x` half an em) at `font-size: 13.5px;
//! font-size-adjust: 0.6; font-optical-sizing: none` are 8093.734375px wide,
//! a used size of 16.1875px (`0.6 * 13.5 / 0.5` is 16.2, 16.1953125 in
//! 1/128 px, the device's 1/64 at a ratio of 2), and its `10ex` 81, `10cap`
//! 129.59375 at both ratios.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;
use rinch_dom::text_query::dom_cursor_to_ifc_offset;

const MISS: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTestCcmp.ttf");
const INK: &[u8] = include_bytes!("../../../assets/fonts/ink-test/RinchInkTest.ttf");
const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");

fn doc(dpr: f32) -> RinchDocument {
    let mut d = RinchDocument::new();
    for (bytes, family) in [(MISS, "Miss"), (INK, "Ink"), (AXIS, "AxisFace")] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(family),
                ..Default::default()
            }),
        );
    }
    d.set_device_pixel_ratio(dpr);
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    d
}

fn block(d: &mut RinchDocument, style: &str) -> NodeId {
    let body = d.body();
    let b: NodeId = d.create_element("div");
    d.set_attribute(b, "style", style);
    d.append_child(body, b);
    b
}

/// `[10ex, 10ch, 10cap, 10ic]` in `font-family: {face}; font-size: 20px;
/// font-size-adjust: {adjust}`.
fn units(face: &str, adjust: &str) -> [f32; 4] {
    let mut d = doc(1.0);
    let blocks = ["ex", "ch", "cap", "ic"].map(|unit| {
        let style = format!(
            "height: 1px; font-family: {face}; font-size: 20px; \
             font-size-adjust: {adjust}; width: 10{unit}"
        );
        block(&mut d, &style)
    });
    d.resolve_layout(800.0, 600.0);
    blocks.map(|b| match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    })
}

#[test]
fn a_face_with_no_x_reads_the_ascent() {
    for adjust in ["none", "from-font", "ch-width 0.5"] {
        assert_eq!(
            units("Miss", adjust),
            [160.0, 100.0, 160.0, 200.0],
            "{adjust}"
        );
    }
    assert_eq!(units("Miss", "0.6"), [120.0, 75.0, 120.0, 200.0]);
    assert_eq!(
        units("Miss", "cap-height 0.9"),
        [180.0, 112.5, 180.0, 200.0]
    );
    for adjust in ["ic-width 0.9", "ic-height 0.9"] {
        assert_eq!(
            units("Miss", adjust),
            [144.0, 90.0, 144.0, 200.0],
            "{adjust}"
        );
    }
}

#[test]
fn an_x_with_no_ink_is_an_aspect_of_one() {
    for adjust in ["none", "from-font", "ch-width 0.5"] {
        assert_eq!(
            units("Ink", adjust),
            [100.0, 100.0, 160.0, 200.0],
            "{adjust}"
        );
    }
    assert_eq!(units("Ink", "0.6"), [100.0, 60.0, 96.0, 200.0]);
}

/// The width of a thousand `x`s, and the block's `10ex` and `10cap`, at
/// `dpr`.
fn axis_at(dpr: f32) -> (f32, f32, f32) {
    let style = "font-family: AxisFace; font-size: 13.5px; font-size-adjust: 0.6; \
                 font-optical-sizing: none";
    let mut d = doc(dpr);
    let text_block = block(&mut d, &format!("white-space: pre; {style}"));
    let text = "x".repeat(1000);
    let t = d.create_text(&text);
    d.append_child(text_block, t);
    let ex = block(&mut d, &format!("height: 1px; {style}; width: 10ex"));
    let cap = block(&mut d, &format!("height: 1px; {style}; width: 10cap"));
    d.resolve_layout(10000.0, 600.0);
    let il = d
        .tree
        .get(text_block.0)
        .unwrap()
        .text_layout
        .as_ref()
        .unwrap();
    let flat = dom_cursor_to_ifc_offset(&il.text_ranges, t.0, 1000).unwrap();
    let thousand = d.query_caret_position(text_block.0, flat).unwrap().0;
    let width = |b: NodeId| match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    };
    (thousand, width(ex), width(cap))
}

#[test]
fn the_used_size_is_whole_64ths_of_a_css_px_at_any_ratio() {
    for dpr in [1.0, 2.0] {
        let (thousand, ex, cap) = axis_at(dpr);
        // 16.1953125px (1/128 px) would be 8097.66.
        assert!(
            (f64::from(thousand) - 8093.734375).abs() < 0.5,
            "dpr {dpr}: a thousand x {thousand}, Chrome 159 8093.734375"
        );
        assert!(
            (ex - 81.0).abs() <= 0.1,
            "dpr {dpr}: 10ex {ex}, Chrome 159 81"
        );
        assert!(
            (cap - 129.59375).abs() <= 0.1,
            "dpr {dpr}: 10cap {cap}, Chrome 159 129.59375"
        );
    }
}
