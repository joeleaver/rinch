//! `size_adjust`: a page of elements under `font-size-adjust` (#3781).
//!
//! Each of the page's paragraphs is `font-size-adjust: ch-width 0.6` in the
//! bench's `opsz` face (`InterOpsz.ttf`, as `text_opsz` sets), at one of a few
//! sizes, and sized in `ch`: a `width` in `ch` reads the face's `0` at the
//! used size the adjustment gives, which the font-metrics provider finds
//! from the face's own metrics (three steps, each reading them at a new
//! optical size). Every paragraph's inline `margin-left` differs, so no two
//! share a cascade, and each asks the provider again.
//!
//! - `restyle`: a class on `<body>` that changes the inherited `color`, so
//!   every paragraph is cascaded again and asks for its `ch` once more.
//! - `text`: every paragraph's text changed, so each is shaped again, and
//!   parley sizes its font under the adjustment.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

/// The bench face (`assets/make_inter_opsz.py`).
const FACE: &[u8] = include_bytes!("../assets/InterOpsz.ttf");
/// The family name `InterOpsz.ttf` registers under.
const FAMILY: &str = "Inter Opsz";

/// Paragraphs on the page.
pub const ADJUSTED_PARAGRAPHS: usize = 200;
/// Distinct font sizes among them, 14px to 17px.
pub const ADJUSTED_SIZES: usize = 4;

const TEXT: [&str; 2] = [
    "Sphinx of black quartz, judge my vow.",
    "Pack my box with five dozen jugs.",
];

/// The page, laid out, and its paragraphs' text nodes.
pub struct SizeAdjustFixture {
    pub doc: RinchDocument,
    pub body: NodeId,
    pub texts: Vec<NodeId>,
    /// Whether `<body>` has the class, and which text the paragraphs show.
    flip: bool,
}

impl SizeAdjustFixture {
    fn toggle_class(&mut self) {
        self.flip = !self.flip;
        let class = if self.flip { "alt" } else { "" };
        self.doc.set_attribute(self.body, "class", class);
        self.doc.resolve_layout(crate::VP.0, crate::VP.1);
    }

    fn flip_texts(&mut self) {
        self.flip = !self.flip;
        let text = TEXT[usize::from(self.flip)];
        for &t in &self.texts {
            self.doc.set_text_content(t, text);
        }
        self.doc.resolve_layout(crate::VP.0, crate::VP.1);
    }
}

fn build() -> SizeAdjustFixture {
    use parley::fontique::Blob;
    crate::alloc::reserve();
    let mut doc = RinchDocument::new();
    doc.font_cx
        .collection
        .register_fonts(Blob::new(std::sync::Arc::new(FACE)), None);
    doc.load_css(&format!(
        "body {{ margin: 0; font-family: '{FAMILY}'; color: black;
                 font-size-adjust: ch-width 0.6; }}
         body.alt {{ color: navy; }}
         p {{ margin: 0; width: 30ch; line-height: 24px; }}"
    ));
    let body = doc.body();
    let mut texts = Vec::with_capacity(ADJUSTED_PARAGRAPHS);
    for i in 0..ADJUSTED_PARAGRAPHS {
        let p = doc.create_element("p");
        let size = 14 + i % ADJUSTED_SIZES;
        doc.set_attribute(
            p,
            "style",
            &format!("font-size: {size}px; margin-left: {i}px"),
        );
        let t = doc.create_text(TEXT[0]);
        doc.append_child(p, t);
        doc.append_child(body, p);
        texts.push(t);
    }
    doc.resolve_layout(crate::VP.0, crate::VP.1);
    SizeAdjustFixture {
        doc,
        body,
        texts,
        flip: false,
    }
}

/// The page, laid out, its class toggled once (so the measured run is the
/// second restyle).
pub fn setup_size_adjust_restyle() -> SizeAdjustFixture {
    let mut f = build();
    f.toggle_class();
    f
}

/// Toggle `<body>`'s class, and lay out.
pub fn op_size_adjust_restyle(mut f: SizeAdjustFixture) -> SizeAdjustFixture {
    f.toggle_class();
    f
}

/// The page, laid out, every text changed once.
pub fn setup_size_adjust_text() -> SizeAdjustFixture {
    let mut f = build();
    f.flip_texts();
    f
}

/// Change every paragraph's text, and lay out.
pub fn op_size_adjust_text(mut f: SizeAdjustFixture) -> SizeAdjustFixture {
    f.flip_texts();
    f
}
