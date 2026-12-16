//! #3781: a `font-size-adjust` used size is searched for once per face, size
//! and adjustment, not once per element. A search reads the face's metrics
//! three times, each at a new optical size, so a page of elements in one font
//! at one size used to pay it for every element's `ch` in every cascade and
//! for every paragraph's layout (twice: its shaping and its line metrics).
//! Each face of the font-metrics provider keeps its answers, and so does the
//! document's layout context (Parley Fork item 30); `size_adjust_searches`
//! counts the searches left.
//!
//! The page: [`PARAGRAPHS`] paragraphs in the generated axis face (an `opsz`
//! axis its `0` and x-height move along) under `ch-width 0.659`, at
//! [`SIZES`] sizes, each `width: 10ch` with its own `margin-left` so that no
//! two share a cascade.

use parley::fontique::{Blob, FontInfoOverride};
use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;
use rinch_dom::perf::Counter;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const PARAGRAPHS: usize = 40;
const SIZES: usize = 2;

struct Page {
    doc: RinchDocument,
    body: NodeId,
    paragraphs: Vec<NodeId>,
    texts: Vec<NodeId>,
}

fn page() -> Page {
    let mut doc = RinchDocument::new();
    doc.font_cx.collection.register_fonts(
        Blob::new(std::sync::Arc::new(AXIS)),
        Some(FontInfoOverride {
            family_name: Some("AxisFace"),
            ..Default::default()
        }),
    );
    doc.load_css(
        "body { margin: 0; font-family: AxisFace; color: black;
                font-size-adjust: ch-width 0.659; }
         body.alt { color: navy; }
         p { margin: 0; width: 10ch; line-height: 30px; }",
    );
    let body = doc.body();
    let (mut paragraphs, mut texts) = (Vec::new(), Vec::new());
    for i in 0..PARAGRAPHS {
        let p = doc.create_element("p");
        let size = 20 + 10 * (i % SIZES);
        doc.set_attribute(
            p,
            "style",
            &format!("font-size: {size}px; margin-left: {i}px"),
        );
        let t = doc.create_text("0000");
        doc.append_child(p, t);
        doc.append_child(body, p);
        paragraphs.push(p);
        texts.push(t);
    }
    Page {
        doc,
        body,
        paragraphs,
        texts,
    }
}

impl Page {
    /// Lay out, and the searches the frame made.
    fn frame(&mut self) -> u64 {
        self.doc.resolve_layout(800.0, 600.0);
        self.doc
            .tree
            .perf
            .end_frame()
            .get(Counter::SizeAdjustSearches)
    }

    fn width(&self, i: usize) -> f32 {
        match self
            .doc
            .tree
            .get(self.paragraphs[i].0)
            .unwrap()
            .computed_style
            .width
        {
            DimensionValue::Length(px) => px,
            other => panic!("width computed to {other:?}"),
        }
    }
}

#[test]
fn each_size_is_searched_for_once() {
    let mut page = page();
    // One search per size by the provider (the paragraphs' `ch`, and
    // `<body>`'s 16px, whose `line-height: normal` reads its font under the
    // adjustment), and one per size by parley (the first paragraph of each
    // size's shaping; its line metrics and every other paragraph are
    // answered).
    assert_eq!(page.frame(), (SIZES + 1 + SIZES) as u64);
    // Chrome 159's used size at 20px is 25.9375px (#3782): 10ch 132.796875.
    let at_20 = page.width(0);
    assert!(
        (f64::from(at_20) - 132.796875).abs() <= 0.02,
        "10ch at 20px: {at_20}"
    );

    // Every paragraph cascaded again (`color` is inherited): every `ch` asked
    // for again, and answered.
    page.doc.set_attribute(page.body, "class", "alt");
    assert_eq!(page.frame(), 0);
    assert_eq!(page.width(0), at_20);

    // Every paragraph shaped again: answered too.
    for &t in &page.texts {
        page.doc.set_text_content(t, "00 00");
    }
    assert_eq!(page.frame(), 0);

    // A size no paragraph had: one search by each.
    page.doc
        .set_attribute(page.paragraphs[0], "style", "font-size: 24px");
    assert_eq!(page.frame(), 2);
}
