//! Who resolves the default font's face for media queries (#3746).
//!
//! The initial family is `serif`, which the tests make the axis face, and
//! the root is in Inter, so nothing but a media query reads the initial
//! font's face. Before #3746 every stylist flush and Device install resolved
//! it, whatever the media queries.

use crate::RinchDocument;
use parley::fontique::{Blob, FontInfoOverride, GenericFamily};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use std::sync::Arc;

const AXIS: &[u8] = include_bytes!("../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

fn register(
    d: &mut RinchDocument,
    bytes: &'static [u8],
    family: &str,
) -> parley::fontique::FamilyId {
    let registered = d.font_cx.collection.register_fonts(
        Blob::new(Arc::new(bytes)),
        Some(FontInfoOverride {
            family_name: Some(family),
            ..Default::default()
        }),
    );
    registered[0].0
}

/// A document laid out once with `css` and one `.a` block, its root in
/// Inter and its initial font the axis face.
fn mount(css: &str) -> RinchDocument {
    let mut d = RinchDocument::new();
    let axis = register(&mut d, AXIS, "AxisSerif");
    d.font_cx
        .collection
        .set_generic_families(GenericFamily::Serif, core::iter::once(axis));
    register(&mut d, INTER, "RootFace");
    d.load_css("html { font-family: RootFace }");
    d.load_css(css);
    let body = d.body();
    let a: NodeId = d.create_element("div");
    d.set_attribute(a, "class", "a");
    d.append_child(body, a);
    d.resolve_layout(800.0, 600.0);
    d
}

fn media_font_resolved(d: &RinchDocument) -> bool {
    let font = d.stylist.device().default_computed_values().get_font();
    d.device_params.font_metrics.is_resolved(font)
}

/// Media queries in px, `em` and `rem` read no face: the initial font's
/// stays unresolved through the layout, a resize (a new Device) and a font
/// registration (which no longer re-evaluates them).
#[test]
fn queries_in_other_units_resolve_no_face() {
    let css = "@media (min-width: 10px) and (max-width: 100em), (min-width: 1rem) { \
               .a { width: 1px } }";
    let mut d = mount(css);
    assert!(!media_font_resolved(&d), "after the first layout");
    d.resolve_layout(900.0, 600.0);
    assert!(!media_font_resolved(&d), "after a resize");
    d.note_fonts_registered();
    d.resolve_layout(900.0, 600.0);
    assert!(!media_font_resolved(&d), "after a font registration");
    assert!(!d.media_font_used());
}

/// Each unit that reads the face marks the Device, and the face is resolved
/// with it.
#[test]
fn queries_in_face_units_resolve_the_face() {
    for unit in [
        "ex", "ch", "cap", "ic", "lh", "rex", "rch", "rcap", "ric", "rlh",
    ] {
        let d = mount(&format!(
            "@media (min-width: 10{unit}) {{ .a {{ width: 1px }} }}"
        ));
        assert!(d.media_font_used(), "{unit}");
        assert!(media_font_resolved(&d), "{unit}");
    }
}

/// The flag outlives the Device that set it (a resize builds a new one),
/// and a font registration re-resolves the face the media queries read.
#[test]
fn the_flag_survives_a_new_device() {
    let mut d = mount("@media (min-width: 10ex) { .a { width: 1px } }");
    d.resolve_layout(900.0, 600.0);
    assert!(d.media_font_used, "folded from the replaced Device");
    d.note_fonts_registered();
    d.resolve_layout(900.0, 600.0);
    assert!(media_font_resolved(&d));
}
