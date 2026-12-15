//! #3449: `ex` and `ch` on a face with an `opsz` axis are read where its text
//! is shaped: at the optical size `font-optical-sizing: auto` (the initial
//! value, #3380) sets, the font size in CSS px clamped to the axis, and under
//! any `font-variation-settings`, which wins for an axis it names. Before the
//! fix rinch read every face at fontique's synthesis only, so both units
//! were the face's default optical size's, whatever the size.
//!
//! The face is the generated "Rinch Axis Test" (`assets/fonts/axis-test`):
//! along `opsz` 8-72 (default 8) its OS/2 x-height goes from 500 to 700 units
//! and its `0` from 400 to 800; along `wght` 400-900 the `0` goes from 400 to
//! 600. Expected widths are Chrome 159.0.8154.58's (Linux, headless): the face
//! loaded with `@font-face`, one block per case styled `font-size: S; width:
//! 10ex` (or `10ch`), its width read with `getBoundingClientRect`:
//!
//! | size | style | `10ex` | `10ch` |
//! |---|---|---|---|
//! | 20px | | 107.59375 | 94.984375 |
//! | 40px | | 240 | 239.984375 |
//! | 4px (opsz clamped to 8) | | 20 | 15.984375 |
//! | 100px (opsz clamped to 72) | | 700 | 799.984375 |
//! | 20px | `font-optical-sizing: none` | 100 | 80 |
//! | 20px | `font-variation-settings: "opsz" 72` | 140 | 159.984375 |
//! | 20px | the same under `none` | 140 | 159.984375 |
//! | 20px | `font-variation-settings: "wght" 900` | 107.59375 | 134.984375 |
//! | 20px | `font-variation-settings: "wght" 900, "opsz" 8` | 100 | 119.984375 |
//!
//! `10cap` (#3466), and `10ex` at 30px, the same way:
//!
//! | size | style | `10ex` | `10cap` |
//! |---|---|---|---|
//! | 20px | | | 163.796875 |
//! | 30px | | 170.6875 | 250.1875 |
//! | 100px (opsz clamped to 72) | | | 900 |
//! | 30px | `font-optical-sizing: none` | | 240 |
//! | 30px | `font-variation-settings: "opsz" 72` | | 270 |
//!
//! The face has no cap height, so `cap` falls back to its ascent: the hhea
//! ascender, 800 units, moved by the `MVAR` `hasc` delta, 0 to 100 along
//! `opsz` (818.75 units at opsz 20, 834.375 at 30). Chrome rounds the delta to
//! whole units as it does the x-height's: 163.8px at 20px (819 units) and
//! 250.2px at 30px (834), each on its 1/64px grid.
//!
//! Chrome's widths are on its 1/64px layout grid, so a `ch` it reports
//! 1/64px short is the exact advance here. The x-height at opsz 20 is 537.5
//! units; Chrome's 107.59375 is 107.6 (538 units, FreeType rounds an `MVAR`
//! delta to whole units) on that grid, which rinch matches by rounding the
//! same way. A child's `font-size: 2ex` reads the parent's face at the
//! parent's size: Chrome's computed size is 21.52px.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");

fn doc() -> RinchDocument {
    let mut d = RinchDocument::new();
    d.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(AXIS)),
        Some(FontInfoOverride {
            family_name: Some("AxisFace"),
            ..Default::default()
        }),
    );
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    d
}

/// A 1px-high block in the axis face styled `style`, in `parent`.
fn block(d: &mut RinchDocument, parent: NodeId, style: &str) -> NodeId {
    let b: NodeId = d.create_element("div");
    d.set_attribute(
        b,
        "style",
        &format!("font-family: AxisFace; height: 1px; {style}"),
    );
    d.append_child(parent, b);
    b
}

fn width(d: &RinchDocument, b: NodeId) -> f32 {
    match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    }
}

/// `10ex` and `10ch` in a block styled `font-size: {size}`, in a parent
/// styled `style`. [`ex_ch_own`] puts `style` on the block itself.
fn ex_ch(size: &str, style: &str) -> (f32, f32) {
    let mut d = doc();
    let body = d.body();
    let parent = block(&mut d, body, &format!("height: auto; {style}"));
    let ex = block(&mut d, parent, &format!("font-size: {size}; width: 10ex"));
    let ch = block(&mut d, parent, &format!("font-size: {size}; width: 10ch"));
    d.resolve_layout(800.0, 600.0);
    (width(&d, ex), width(&d, ch))
}

/// `10ex` and `10ch` in a block styled `font-size: {size}; {style}`, `style`
/// declared **before** the `width` that uses the unit (#3463).
///
/// Stylo cascaded `font-optical-sizing` and `font-variation-settings` with
/// the non-prioritary longhands, in declaration order, so `width: 10ex` was
/// computed before them and read the face at the inherited optical size and
/// variations. rinch's Stylo fork makes both prioritary, applied with
/// `font-weight` before any property that can hold a font-relative length,
/// as Chrome computes them, so the order no longer matters.
fn ex_ch_own(size: &str, style: &str) -> (f32, f32) {
    let mut d = doc();
    let body = d.body();
    let ex = block(
        &mut d,
        body,
        &format!("font-size: {size}; {style}; width: 10ex"),
    );
    let ch = block(
        &mut d,
        body,
        &format!("font-size: {size}; {style}; width: 10ch"),
    );
    d.resolve_layout(800.0, 600.0);
    (width(&d, ex), width(&d, ch))
}

/// Within Chrome's 1/64px layout unit. Chrome's widths are written as it
/// reports them, which an `f32` holds exactly but clippy reads as too precise.
#[track_caller]
fn assert_chrome(got: (f32, f32), chrome: (f64, f64)) {
    let near = |g: f32, c: f64| (f64::from(g) - c).abs() <= 0.02;
    assert!(
        near(got.0, chrome.0) && near(got.1, chrome.1),
        "(10ex, 10ch): got {got:?}, Chrome 159 {chrome:?}"
    );
}

#[test]
fn auto_reads_the_units_at_the_font_size() {
    assert_chrome(ex_ch("20px", ""), (107.59375, 94.984375));
    assert_chrome(ex_ch("40px", ""), (240.0, 239.984375));
}

#[test]
fn a_size_past_the_axis_reads_its_end() {
    assert_chrome(ex_ch("4px", ""), (20.0, 15.984375));
    assert_chrome(ex_ch("100px", ""), (700.0, 799.984375));
}

#[test]
fn none_reads_the_default_optical_size() {
    assert_chrome(ex_ch("20px", "font-optical-sizing: none"), (100.0, 80.0));
}

#[test]
fn font_variation_settings_are_read_too() {
    let opsz_72 = "font-variation-settings: 'opsz' 72";
    assert_chrome(ex_ch("20px", opsz_72), (140.0, 159.984375));
    assert_chrome(
        ex_ch("20px", &format!("font-optical-sizing: none; {opsz_72}")),
        (140.0, 159.984375),
    );
    // An axis other than `opsz`; the optical size still applies.
    assert_chrome(
        ex_ch("20px", "font-variation-settings: 'wght' 900"),
        (107.59375, 134.984375),
    );
    assert_chrome(
        ex_ch("20px", "font-variation-settings: 'wght' 900, 'opsz' 8"),
        (100.0, 119.984375),
    );
}

/// The same element's `font-optical-sizing` and `font-variation-settings`,
/// declared before `width`, are what `ex` and `ch` read, as an inherited
/// value is (#3463): every case of the tests above with a style, on the
/// block itself. Before the fork made them prioritary each read the face at
/// the inherited optical size: `none` gave Chrome's `auto` widths
/// (107.59375, 94.984375).
#[test]
fn the_elements_own_axes_declared_before_the_unit_are_read() {
    for (style, chrome) in [
        ("font-optical-sizing: none", (100.0, 80.0)),
        ("font-variation-settings: 'opsz' 72", (140.0, 159.984375)),
        (
            "font-optical-sizing: none; font-variation-settings: 'opsz' 72",
            (140.0, 159.984375),
        ),
        (
            "font-variation-settings: 'wght' 900",
            (107.59375, 134.984375),
        ),
        (
            "font-variation-settings: 'wght' 900, 'opsz' 8",
            (100.0, 119.984375),
        ),
    ] {
        let own = ex_ch_own("20px", style);
        assert!(
            own == ex_ch("20px", style),
            "{style:?}: on the element {own:?}, inherited {:?}",
            ex_ch("20px", style)
        );
        assert_chrome(own, chrome);
    }
}

/// The `font` shorthand resets both properties (css-fonts-4 §2.9), in
/// declaration order with the longhands it is cascaded among: a `none`
/// before it is reset to `auto`, a `none` after it stands. Chrome 159: the
/// first is `auto`'s (107.59375, 94.984375), the second `none`'s (100, 80).
#[test]
fn the_font_shorthand_resets_them_in_declaration_order() {
    let font = "font: 20px AxisFace";
    assert_chrome(
        ex_ch_own("20px", &format!("font-optical-sizing: none; {font}")),
        (107.59375, 94.984375),
    );
    assert_chrome(
        ex_ch_own("20px", &format!("{font}; font-optical-sizing: none")),
        (100.0, 80.0),
    );
}

/// `10cap` in a block styled `font-size: {size}`, in a parent styled
/// `style` (as [`ex_ch`]), and in a block styled `style` before its `width`
/// (as [`ex_ch_own`]); the two must agree (#3463).
fn cap(size: &str, style: &str) -> f32 {
    let mut d = doc();
    let body = d.body();
    let parent = block(&mut d, body, &format!("height: auto; {style}"));
    let cap = block(&mut d, parent, &format!("font-size: {size}; width: 10cap"));
    let own = block(
        &mut d,
        body,
        &format!("font-size: {size}; {style}; width: 10cap"),
    );
    d.resolve_layout(800.0, 600.0);
    assert_eq!(width(&d, cap), width(&d, own), "10cap at {size} {style:?}");
    width(&d, cap)
}

#[test]
fn cap_falls_back_to_the_ascent_moved_and_rounded() {
    for (size, style, chrome) in [
        ("20px", "", 163.796875),
        ("30px", "", 250.1875),
        ("100px", "", 900.0),
        ("30px", "font-optical-sizing: none", 240.0),
        ("30px", "font-variation-settings: 'opsz' 72", 270.0),
    ] {
        let got = cap(size, style);
        assert!(
            (f64::from(got) - chrome).abs() <= 0.02,
            "10cap at {size} {style:?}: got {got}, Chrome 159 {chrome}"
        );
    }
}

/// 568.75 units at opsz 30 is read as 569, as FreeType rounds the `MVAR`
/// delta: 170.7px, which Chrome reports on its grid as 170.6875.
#[test]
fn an_x_height_three_quarters_between_units_rounds_up() {
    assert_chrome(ex_ch("30px", ""), (170.6875, 161.390625));
}

#[test]
fn a_font_size_in_ex_reads_the_parent_at_its_size() {
    let mut d = doc();
    let body = d.body();
    let parent = block(&mut d, body, "font-size: 20px; height: auto");
    let child = block(&mut d, parent, "font-size: 2ex");
    // rinch's computed `font-size: 21.52px` is itself 21.53125 (1/64px).
    let chrome = block(&mut d, body, "font-size: 21.52px");
    d.resolve_layout(800.0, 600.0);
    let size = |n: NodeId| d.tree.get(n.0).unwrap().computed_style.font_size;
    assert_eq!(size(child), size(chrome), "Chrome: 21.52px");
}

#[test]
fn a_new_font_size_reads_the_new_optical_size() {
    let mut d = doc();
    let body = d.body();
    let b = block(&mut d, body, "font-size: 20px; width: 10ex");
    d.resolve_layout(800.0, 600.0);
    assert!((width(&d, b) - 107.6).abs() <= 0.02, "{}", width(&d, b));
    d.set_attribute(
        b,
        "style",
        "font-family: AxisFace; height: 1px; font-size: 40px; width: 10ex",
    );
    d.resolve_layout(800.0, 600.0);
    assert!((width(&d, b) - 240.0).abs() <= 0.02, "{}", width(&d, b));
}
