//! #3305 — the two paint-time shapers read the OpenType features too: the
//! `text-overflow: ellipsis` "…" (`EllipsisStyle`) and paint's on-demand
//! fallback, which shapes a text node whose IFC root has no live layout.
//! The oracle is paint itself: a recording painter keeps every glyph run
//! `paint_document` draws, with its glyph ids and normalized coordinates.

use peniko::kurbo::{Affine, Stroke};
use peniko::{Brush, Fill, FontData};
use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::node::RawNodeId;
use rinch_dom::paint::painter::{
    BlendMode, GlyphSynthesis, PaintGlyph, PaintImage, PaintShape, Painter,
};
use rinch_dom::testing::query_selector;

const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const GROTESK: &[u8] = include_bytes!("../../../assets/fonts/SpaceGrotesk-VariableFont_wght.ttf");
const VW: f32 = 800.0;
const VH: f32 = 400.0;

/// One painted glyph run: its glyph ids and its normalized coordinates.
#[derive(Debug, Clone, PartialEq)]
struct Run {
    ids: Vec<u32>,
    coords: Vec<i16>,
}

#[derive(Default)]
struct Recorder {
    runs: Vec<Run>,
}

impl Painter for Recorder {
    fn reset(&mut self) {
        self.runs.clear();
    }
    fn fill(&mut self, _: Fill, _: Affine, _: &Brush, _: &PaintShape) {}
    fn stroke(&mut self, _: &Stroke, _: Affine, _: &Brush, _: &PaintShape) {}
    #[allow(clippy::too_many_arguments)]
    fn draw_glyphs(
        &mut self,
        _: &FontData,
        _: f32,
        _: Affine,
        _: GlyphSynthesis,
        _: &Brush,
        _: bool,
        coords: &[i16],
        glyphs: &[PaintGlyph],
    ) {
        self.runs.push(Run {
            ids: glyphs.iter().map(|g| g.id).collect(),
            coords: coords.to_vec(),
        });
    }
    fn draw_image(&mut self, _: &PaintImage<'_>, _: Affine) {}
    fn push_clip(&mut self, _: Fill, _: Affine, _: &PaintShape) {}
    fn push_layer(&mut self, _: BlendMode, _: f32, _: Affine, _: &PaintShape) {}
    fn pop_layer(&mut self) {}
}

fn register(doc: &mut RinchDocument, face: &'static [u8], family: &'static str) {
    use parley::fontique::{Blob, FontInfoOverride};
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(face)),
        Some(FontInfoOverride {
            family_name: Some(family),
            ..Default::default()
        }),
    );
}

fn mount(css: &str, html: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    register(&mut doc, INTER, "ProbeFace");
    register(&mut doc, GROTESK, "VarFace");
    doc.load_css(&format!(
        "body {{ margin: 0; font: 20px/30px ProbeFace; }} p {{ margin: 0; }} {css}"
    ));
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(VW, VH);
    doc
}

fn by_id(doc: &RinchDocument, id: &str) -> RawNodeId {
    query_selector(&doc.tree, &format!("#{id}"))[0]
}

fn painted(doc: &mut RinchDocument) -> Vec<Run> {
    let mut painter = Recorder::default();
    let mut cx: parley::LayoutContext<Brush> = parley::LayoutContext::new();
    rinch_dom::paint::paint_document(
        &doc.tree,
        &mut painter,
        1.0,
        (VW, VH),
        &mut doc.font_cx,
        &mut cx,
    );
    painter.runs
}

/// The "…" of a truncated line is shaped in the root's style, features and
/// axes included: set in the variable Space Grotesk at `"wght" 700`, the
/// "…" run carries the same axis coordinate as the text before it. Shaped
/// without the variations it would take the coordinate `font-weight: 400`
/// gives the face.
#[test]
fn the_ellipsis_is_shaped_with_the_roots_variations() {
    let mut doc = mount(
        "#p { font-family: VarFace; font-variation-settings: \"wght\" 700; width: 120px; \
              white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }",
        "<p id=p>Hamburgefonts Hamburgefonts</p>",
    );
    let runs = painted(&mut doc);
    assert!(runs.len() >= 2, "the text and its ellipsis: {runs:?}");
    let ellipsis = runs.last().unwrap();
    assert_eq!(ellipsis.ids.len(), 1, "the last run is the \"…\": {runs:?}");
    assert!(!runs[0].coords.is_empty(), "the text sits on the wght axis");
    assert_eq!(ellipsis.coords, runs[0].coords, "every run: {runs:?}");
}

/// Paint's on-demand fallback shapes a text node whose IFC root has no live
/// `InlineLayout` (reached, as `letter_word_spacing_tests` reaches it, by
/// dropping the root's layout after resolving). It shapes with the
/// features, so the digits painted are the tabular glyphs layout measured.
#[test]
fn the_on_demand_paint_fallback_shapes_with_the_features() {
    let mut doc = mount(
        "#p { font-variant-numeric: tabular-nums; }",
        "<p id=p>1234567890</p>",
    );
    let p = by_id(&doc, "p");
    let laid_out = painted(&mut doc);
    assert_eq!(laid_out.len(), 1, "{laid_out:?}");
    doc.tree.get_mut(p).expect("the paragraph").text_layout = None;
    let fallback = painted(&mut doc);
    assert_eq!(
        fallback, laid_out,
        "the fallback painted the tabular digits"
    );
    // Positive control: the same digits without the feature paint other ids.
    let mut plain = mount("", "<p id=p>1234567890</p>");
    assert_ne!(painted(&mut plain)[0].ids, laid_out[0].ids);
}
