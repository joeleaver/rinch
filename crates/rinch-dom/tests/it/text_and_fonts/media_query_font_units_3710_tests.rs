//! #3710: a media query's `lh` and `rlh` read the default font's
//! `line-height: normal`, and its `ex` and `ch` the default font's metrics.
//!
//! Stylo evaluates media queries against the initial style, so its
//! font-relative units read the initial font at `medium` (16px). Chrome 159
//! (Linux, headless; initial font Times New Roman) answers
//! `matchMedia("(min-width: <n>lh)")` at 18px a line, the height of a
//! `font: initial` line, not `1.2em` (19.2px); `rlh` the same. And a line of
//! Inter at 16px is 20px (`line_height_units_3695_3698_tests.rs`).
//!
//! rinch's provider answers `normal` from the face, but a face is resolved
//! only after a cascade asked for it, and nothing re-evaluates a media query
//! then: a query evaluated before the default font's face was resolved kept
//! `1.2em` (and `ex`/`ch` `0.5em`) until a resize built a new Device and
//! asked again. The root's own `normal` line resolves the default font in
//! most documents (`sync_root_line_height`), and the first layout's resize
//! from the 0x0 viewport re-evaluates every query, so the case is a sheet
//! loaded after the first layout in a document whose root has another font.
//! The default font's face is now resolved before any media query is
//! evaluated (`RinchDocument::resolve_media_font`), and again when fonts are
//! registered, which restyles the document if an answer flipped.
//!
//! The tests make Inter the `serif` generic, the initial family, so the
//! media queries' line is Inter's 20px, and give `<html>` the axis face.
//! At 800px `41lh` is 820px and does not match, where the fallback's 787px
//! did.

use parley::fontique::{Blob, FontInfoOverride, GenericFamily};
use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

/// Register `bytes` as `family` and make it the `serif` generic.
fn serif(d: &mut RinchDocument, bytes: &'static [u8], family: &str) {
    let registered = d.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(bytes)),
        Some(FontInfoOverride {
            family_name: Some(family),
            ..Default::default()
        }),
    );
    let id = registered[0].0;
    d.font_cx
        .collection
        .set_generic_families(GenericFamily::Serif, core::iter::once(id));
}

/// A document whose initial font is `family`, its root in another face,
/// laid out once at 800x600, then given `css` and one `.a` block.
fn mount(bytes: &'static [u8], family: &str, css: &str) -> (RinchDocument, NodeId) {
    let mut d = RinchDocument::new();
    serif(&mut d, bytes, family);
    d.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(AXIS)),
        Some(FontInfoOverride {
            family_name: Some("RootFace"),
            ..Default::default()
        }),
    );
    d.load_css("html { font-family: RootFace }");
    d.resolve_layout(800.0, 600.0);
    d.load_css(css);
    let body = d.body();
    let a: NodeId = d.create_element("div");
    d.set_attribute(a, "class", "a");
    d.append_child(body, a);
    (d, a)
}

fn width(d: &RinchDocument, a: NodeId) -> f32 {
    match d.tree.get(a.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    }
}

const CSS: &str = "
    .a { height: 1px; width: 1px; }
    @media (min-width: 41lh) { .a { width: 2px; } }
    @media (min-width: 41rlh) { .a { height: 2px; } }
";

fn height(d: &RinchDocument, a: NodeId) -> f32 {
    match d.tree.get(a.0).unwrap().computed_style.height {
        DimensionValue::Length(h) => h,
        other => panic!("height computed to {other:?}"),
    }
}

#[test]
fn lh_and_rlh_in_a_media_query_are_the_default_fonts_normal_line() {
    let (mut d, a) = mount(INTER, "InterSerif", CSS);
    d.resolve_layout(800.0, 600.0);
    assert_eq!(
        (width(&d, a), height(&d, a)),
        (1.0, 1.0),
        "41lh and 41rlh are 820px against Inter's 20px line"
    );
    // At 820 both match: the line is 20px, not more.
    d.resolve_layout(820.0, 600.0);
    assert_eq!((width(&d, a), height(&d, a)), (2.0, 2.0));
}

#[test]
fn ex_and_ch_in_a_media_query_read_the_default_fonts_metrics() {
    // Inter at 16px: 10ex 87.34375, 10ch 100.9375 (Chrome 159). At 800px
    // neither 100ex (873px) nor 100ch (1009px) matches, where the 0.5em
    // fallback's 800px did; at 1020px both do.
    let css = "
        .a { height: 1px; width: 1px; }
        @media (min-width: 100ch) { .a { width: 2px; } }
        @media (min-width: 100ex) { .a { height: 2px; } }
    ";
    let (mut d, a) = mount(INTER, "InterSerif", css);
    d.resolve_layout(800.0, 600.0);
    assert_eq!((width(&d, a), height(&d, a)), (1.0, 1.0), "at 800px");
    d.resolve_layout(1020.0, 600.0);
    assert_eq!((width(&d, a), height(&d, a)), (2.0, 2.0), "at 1020px");
}

#[test]
fn a_registered_default_font_re_evaluates_the_query() {
    // The axis face's line at 16px is 16px (Chrome 159): 41lh is 656px,
    // which 800px matches. Once Inter is the initial font the line is 20px
    // and the query no longer matches, with no resize to ask it again.
    let (mut d, a) = mount(AXIS, "AxisSerif", CSS);
    d.resolve_layout(800.0, 600.0);
    assert_eq!(width(&d, a), 2.0, "41lh is 656px against the axis face");
    serif(&mut d, INTER, "InterSerif");
    d.note_fonts_registered();
    d.resolve_layout(800.0, 600.0);
    assert_eq!(width(&d, a), 1.0, "41lh is 820px against Inter");
}
