//! `text_opsz`: re-shaping text set in a face with an `opsz` axis (#3450).
//!
//! Under `font-optical-sizing: auto` (the initial value, #3380) parley sets a
//! face's `opsz` axis to the font size, so every size is its own variation
//! location: its own shaper instance and plan in parley's shaper caches, and
//! its own run metrics. Rinch's bundled Inter has no `fvar`, so no other
//! scenario reaches that path; this one sets its text in `InterOpsz.ttf`
//! (`assets/make_inter_opsz.py`: Inter's own GSUB and GPOS, with an `opsz`
//! axis), at more distinct sizes than parley's shaper caches hold (16).
//!
//! The `none` variant is the same page under `font-optical-sizing: none`:
//! what shaping costs on the face when every size is the default location.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

/// The bench face (`assets/make_inter_opsz.py`).
const FACE: &[u8] = include_bytes!("../assets/InterOpsz.ttf");
/// The family name `InterOpsz.ttf` registers under.
const FAMILY: &str = "Inter Opsz";

/// Distinct font sizes, 12px to 35px: more than the 16 entries each of
/// parley's shaper caches holds.
pub const OPSZ_SIZES: usize = 24;
/// Paragraphs at each size; the sizes cycle, so one size's paragraphs are
/// shaped 24 sizes apart.
pub const OPSZ_REPEATS: usize = 2;

/// A document of `OPSZ_SIZES × OPSZ_REPEATS` paragraphs, and their text
/// nodes.
pub struct OpszFixture {
    pub doc: RinchDocument,
    pub texts: Vec<NodeId>,
    /// Which of the two texts the paragraphs show now.
    flip: bool,
}

const TEXT: [&str; 2] = [
    "Sphinx of black quartz, judge my vow. The five boxing wizards jump quickly.",
    "Pack my box with five dozen liquor jugs. How vexingly quick daft zebras jump!",
];

impl OpszFixture {
    /// Set every paragraph's text to the other sentence, and lay out: each
    /// paragraph is shaped again.
    fn flip_texts(&mut self) {
        self.flip = !self.flip;
        let text = TEXT[usize::from(self.flip)];
        for &t in &self.texts {
            self.doc.set_text_content(t, text);
        }
        self.doc.resolve_layout(crate::VP.0, crate::VP.1);
    }
}

fn build(optical_sizing: &str) -> OpszFixture {
    use parley::fontique::Blob;
    crate::alloc::reserve();
    let mut doc = RinchDocument::new();
    doc.font_cx
        .collection
        .register_fonts(Blob::new(std::sync::Arc::new(FACE)), None);
    doc.load_css(&format!(
        "body {{ margin: 0; font-family: '{FAMILY}'; font-optical-sizing: {optical_sizing}; }}
         p {{ margin: 0; line-height: 40px; }}"
    ));
    let body = doc.body();
    let mut texts = Vec::with_capacity(OPSZ_SIZES * OPSZ_REPEATS);
    for i in 0..OPSZ_SIZES * OPSZ_REPEATS {
        let p = doc.create_element("p");
        doc.set_attribute(p, "style", &format!("font-size: {}px", 12 + i % OPSZ_SIZES));
        let t = doc.create_text(TEXT[0]);
        doc.append_child(p, t);
        doc.append_child(body, p);
        texts.push(t);
    }
    doc.resolve_layout(crate::VP.0, crate::VP.1);
    let mut f = OpszFixture {
        doc,
        texts,
        flip: false,
    };
    // Once, so the measured run is the second change, not the first.
    f.flip_texts();
    f
}

/// The page under `font-optical-sizing: auto`, laid out, every text changed
/// once.
pub fn setup_text_opsz_auto() -> OpszFixture {
    build("auto")
}

/// The page under `font-optical-sizing: none`.
pub fn setup_text_opsz_none() -> OpszFixture {
    build("none")
}

/// Change every paragraph's text, and lay out.
pub fn op_text_opsz(mut f: OpszFixture) -> OpszFixture {
    f.flip_texts();
    f
}
